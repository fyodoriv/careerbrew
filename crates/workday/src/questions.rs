//! Question records, rechecks and restricted projections.

use crate::{digest, emit, field, one_line, stamp, text, value_error, Result};
use careerbrew_vault::cli::editor_argv;
use chrono::{DateTime, Duration, NaiveDate};
use regex::Regex;
use serde_json::{json, Map, Value};
use std::os::unix::process::CommandExt;
use std::os::unix::process::ExitStatusExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration as StdDuration, Instant};
use wait_timeout::ChildExt;

pub const SIGNIN: &str = "careerbrew:signin";
pub const REVIEW_PR: &str = "careerbrew:review-pr";
pub const CARRY_DAYS: i64 = 14;
pub const MAX_TEXT: usize = 200;
pub const MAX_OPTION: usize = 80;
pub const MAX_OPTIONS: usize = 6;
pub const MAX_RECHECK: usize = 500;
pub const VERIFY_SECONDS: u64 = 120;
/// All rechecks of a day start or a day end together.
pub const SWEEP_SECONDS: u64 = 20;
pub const NOT_CHECKED: &str = "not checked, time limit";
pub const CLOSE_EVENT_ERROR: &str = "QuestionCloseEventError";
const PUBLIC: &[&str] = &[
    "id",
    "step",
    "steps",
    "source",
    "createdAt",
    "day",
    "closed",
    "closedAt",
];

pub trait RecheckProvider {
    fn signin(&self, root: &Path, command: &str) -> Result<(bool, String)>;
    /// `deadline` is the number of seconds that are left for the check.
    fn review_pr(&self, root: &Path, url: &str, deadline: Option<f64>) -> Result<(String, String)>;
    fn may_run(&self, root: &Path, source: &str) -> Result<bool>;
    /// The state of a plain pull request link: the PR's own, and the owner's
    /// review that the question asks for. None: the agent checks the link.
    fn link_pr(
        &self,
        _root: &Path,
        _question: &Value,
        _deadline: Option<f64>,
    ) -> Result<Option<(String, String)>> {
        Ok(None)
    }
}

pub struct LocalRechecks;

/// Typed component boundary for rust-14's review provider. The provider stays
/// outside this crate until that lane lands; question orchestration does not
/// depend on its HTTP or connector implementation.
pub struct ReviewRechecks<F> {
    review: F,
}

impl<F> ReviewRechecks<F> {
    pub fn new(review: F) -> Self {
        Self { review }
    }
}

impl<F> RecheckProvider for ReviewRechecks<F>
where
    F: Fn(&Path, &str, Option<f64>) -> Result<(String, String)>,
{
    fn signin(&self, root: &Path, command: &str) -> Result<(bool, String)> {
        LocalRechecks.signin(root, command)
    }

    fn review_pr(&self, root: &Path, url: &str, deadline: Option<f64>) -> Result<(String, String)> {
        (self.review)(root, url, deadline)
    }

    fn may_run(&self, root: &Path, source: &str) -> Result<bool> {
        LocalRechecks.may_run(root, source)
    }
}

impl RecheckProvider for LocalRechecks {
    fn signin(&self, _root: &Path, command: &str) -> Result<(bool, String)> {
        run_verify(command)
    }

    fn review_pr(
        &self,
        _root: &Path,
        _url: &str,
        _deadline: Option<f64>,
    ) -> Result<(String, String)> {
        Ok((
            "unknown".into(),
            "review recheck: could not verify PR state".into(),
        ))
    }

    fn may_run(&self, _root: &Path, source: &str) -> Result<bool> {
        if !source.starts_with("plugin:") {
            return Ok(true);
        }
        let name = source.split_once(':').map(|(_, name)| name).unwrap_or("");
        let installed = careerbrew_setup::plugins::installed()
            .map_err(|error| crate::error(error.class, error.message))?;
        Ok(installed.into_iter().any(|plugin| {
            plugin.name == name
                && field(&plugin.entry, "exec_allowed")
                    .and_then(Value::as_bool)
                    .unwrap_or(false)
        }))
    }
}

pub fn kind(recheck: &str) -> String {
    if recheck.is_empty() {
        "none".into()
    } else if recheck.starts_with("https://") || recheck.starts_with("http://") {
        "url".into()
    } else if recheck.starts_with(REVIEW_PR) {
        "review-pr".into()
    } else if recheck == SIGNIN {
        "signin".into()
    } else {
        "command".into()
    }
}

pub fn qid(step: &str, text: &str) -> String {
    format!("q-{}", &digest(&format!("{step}\n{text}"))[..8])
}

pub fn row_id(step: &str) -> String {
    format!("b-{}", &digest(step)[..8])
}

pub fn age(created: &str, at: DateTime<chrono::FixedOffset>) -> String {
    let Some(then) = careerbrew_vault::clock::parse(created)
        .ok()
        .and_then(|(naive, offset)| {
            // A naive time is in the zone of `at`.
            naive
                .and_local_timezone(offset.unwrap_or(*at.offset()))
                .single()
        })
    else {
        return "unknown".into();
    };
    let minutes = ((at - then).num_seconds().max(0) as f64 / 60.0).floor() as i64;
    if minutes < 60 {
        format!("{minutes} min")
    } else if minutes < 48 * 60 {
        format!("{} h", minutes / 60)
    } else {
        format!("{} d", minutes / (24 * 60))
    }
}

fn limited(field_name: &str, value: &str, limit: usize) -> Result<String> {
    let value = one_line(value);
    if value.chars().count() > limit {
        return Err(value_error(format!(
            "keep {field_name} short: {} characters, at most {limit}",
            value.chars().count()
        )));
    }
    Ok(value)
}

fn review_pr_url(value: &str) -> Result<String> {
    let (prefix, url) = value.split_once(' ').unwrap_or((value, ""));
    if prefix != REVIEW_PR || url.is_empty() {
        return Err(value_error(
            "--recheck: use careerbrew:review-pr followed by one HTTPS PR link",
        ));
    }
    let pattern = Regex::new(r"(?i)^https://(?P<host>[a-z0-9][a-z0-9.-]*)/(?P<owner>[a-z0-9][a-z0-9-]*)/(?P<repo>[a-z0-9_.-]+)/pull/(?P<number>[1-9][0-9]{0,15})$").expect("PR link");
    let valid_repo = pattern
        .captures(url)
        .is_some_and(|parts| !matches!(&parts["repo"], "." | ".."));
    if !valid_repo {
        return Err(value_error("--recheck: use one HTTPS pull request link"));
    }
    Ok(url.to_owned())
}

/// Where this machine keeps the marks of the recheck commands saved here.
/// The folder is outside the data root, so imported or synced data has none.
fn state_dir() -> Option<std::path::PathBuf> {
    let set = |key: &str| {
        std::env::var_os(key)
            .map(std::path::PathBuf::from)
            .filter(|path| path.is_absolute())
    };
    set("XDG_STATE_HOME").or_else(|| set("HOME").map(|home| home.join(".local/state")))
}

fn mark(state: &Path, root: &Path, recheck: &str) -> std::path::PathBuf {
    let root = root.canonicalize().unwrap_or_else(|_| root.to_owned());
    state
        .join("careerbrew/rechecks")
        .join(digest(&format!("{}\0{recheck}", root.display())))
}

/// Mark a recheck command as saved by a command on this machine. Only a
/// command needs the mark: a link or a sign-in recheck starts no program.
pub fn trust_in(state: &Path, root: &Path, recheck: &str) -> std::io::Result<()> {
    if kind(recheck) != "command" {
        return Ok(());
    }
    let path = mark(state, root, recheck);
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    std::fs::write(path, "")
}

/// `trust_in` for this user. A mark that cannot be written is not an error:
/// the question then stays open until a person checks it.
pub fn trust(root: &Path, recheck: &str) {
    if let Some(state) = state_dir() {
        let _ = trust_in(&state, root, recheck);
    }
}

fn trusted(root: &Path, recheck: &str) -> bool {
    state_dir().is_some_and(|state| mark(&state, root, recheck).is_file())
}

/// A command recheck that runs only after a yes on this machine (#3189): the
/// update before this one saved no marks, and synced data has none.
pub fn waits_for_yes(
    root: &Path,
    recheck: &str,
    source: &str,
    provider: &dyn RecheckProvider,
) -> bool {
    kind(recheck) == "command"
        && !trusted(root, recheck)
        && (!source.starts_with("plugin:") || provider.may_run(root, source).unwrap_or(false))
}

/// What the rechecks of a day start or a day end did.
#[derive(Default)]
pub struct Swept {
    /// The id of each closed question, and why.
    pub closed: Vec<(String, String)>,
    /// The open questions that the time limit left without a check.
    pub unchecked: Vec<String>,
}

impl Swept {
    /// One line for each question that closed or that was not checked.
    pub fn lines(&self) -> String {
        let closed = self
            .closed
            .iter()
            .map(|(id, why)| format!("question {id} closed: {why}\n"));
        let unchecked = self
            .unchecked
            .iter()
            .map(|id| format!("question {id} open: {NOT_CHECKED}\n"));
        closed.chain(unchecked).collect()
    }
}

/// Run each open recheck, as the day's start and end do. A question that has
/// its answer closes and says why. A recheck that fails or cannot run leaves
/// its question open. All the rechecks together get `SWEEP_SECONDS`: the ones
/// that do not fit stay open as not checked. `skip` names questions that the
/// caller checks itself.
pub fn sweep(
    root: &Path,
    day: NaiveDate,
    provider: &dyn RecheckProvider,
    skip: &[String],
) -> Swept {
    sweep_until(root, day, provider, skip, sweep_deadline())
}

/// Start one allowance for the handoff and the remaining questions.
pub fn sweep_deadline() -> Instant {
    Instant::now() + crate::wait_limit(StdDuration::from_secs(SWEEP_SECONDS))
}

/// Check the remaining questions with the time left after the handoff.
pub fn sweep_until(
    root: &Path,
    day: NaiveDate,
    provider: &dyn RecheckProvider,
    skip: &[String],
    until: Instant,
) -> Swept {
    let mut swept = Swept::default();
    let today = day.format("%Y-%m-%d").to_string();
    for question in open_records(root, day).unwrap_or_default() {
        let id = text(field(&question, "id"));
        let step = text(field(&question, "step"));
        let saved_on = text(field(&question, "day"));
        let recheck = kind(&text(field(&question, "recheck")));
        if skip.contains(&id)
            || matches!(recheck.as_str(), "none" | "url")
            || quiet_question(root, &step, &saved_on, &today).unwrap_or(true)
        {
            continue;
        }
        let Ok((state, why)) = check_until(root, &question, provider, until) else {
            continue;
        };
        if why == NOT_CHECKED {
            swept.unchecked.push(id.clone());
        }
        if state != "closed" {
            continue;
        }
        let expected = (recheck == "review-pr").then_some(&question);
        let Ok(question_day) = crate::day(&saved_on) else {
            continue;
        };
        if close(root, &id, &why, question_day, expected).unwrap_or(false) {
            swept.closed.push((id, why));
        }
    }
    swept
}

/// Keep at most `limit` questions in the batched ask: the ones that stop a
/// step first, then the ones that stop running work, the oldest first. The
/// ids of the others go to `waiting`. A limit of 0 changes nothing.
pub fn cap(got: &mut Value, limit: usize) {
    let Some(ask) = got.get_mut("ask").and_then(Value::as_array_mut) else {
        return;
    };
    if limit == 0 || ask.len() <= limit {
        return;
    }
    ask.sort_by_cached_key(|question| {
        let stops_steps = field(question, "steps")
            .and_then(Value::as_array)
            .is_some_and(|steps| !steps.is_empty());
        let step = text(field(question, "step"));
        let stops_work = text(field(question, "source")) == "row"
            || step.starts_with("session:")
            || step.starts_with("loop:");
        let rank = if stops_steps {
            0
        } else if stops_work {
            1
        } else {
            2
        };
        let stamp = text(field(question, "createdAt"));
        let created =
            careerbrew_vault::clock::aware_at(&stamp).map_or(i64::MAX, |at| at.timestamp());
        (rank, created)
    });
    let waiting = ask
        .split_off(limit)
        .iter()
        .map(|question| text(field(question, "id")))
        .collect::<Vec<_>>();
    if let Some(agent) = got.get_mut("agent").and_then(Value::as_array_mut) {
        agent.retain(|id| !waiting.iter().any(|held| id.as_str() == Some(held)));
    }
    got["waiting"] = json!(waiting);
}

pub fn check_recheck(value: &str) -> Result<String> {
    let value = value.trim();
    if value.is_empty() || matches!(kind(value).as_str(), "url" | "signin") {
        if value
            .chars()
            .any(|ch| matches!(ch, '\n' | '\r' | '\0' | ' '))
        {
            return Err(value_error(
                "--recheck: a link has no spaces or line breaks",
            ));
        }
        return Ok(value.to_owned());
    }
    if value.chars().count() > MAX_RECHECK
        || value.chars().any(|ch| matches!(ch, '\n' | '\r' | '\0'))
    {
        return Err(value_error(format!(
            "--recheck: use one line of at most {MAX_RECHECK} characters"
        )));
    }
    if kind(value) == "review-pr" {
        review_pr_url(value)?;
        return Ok(value.to_owned());
    }
    editor_argv(value).map_err(|_| value_error("--recheck: the command has an unclosed quote"))?;
    Ok(value.to_owned())
}

#[allow(clippy::too_many_arguments)]
pub fn record(
    step: &str,
    text: &str,
    options: Option<&[String]>,
    pick: &str,
    recheck: &str,
    source: &str,
    ident: &str,
    steps: Option<&[String]>,
) -> Result<Value> {
    let text = limited("the question", text, MAX_TEXT)?;
    if text.is_empty() {
        return Err(value_error("the question text is empty"));
    }
    let mut opts = Vec::new();
    for option in options.unwrap_or(&[]) {
        let option = limited("an --option", option, MAX_OPTION)?;
        if !option.is_empty() && !opts.contains(&option) {
            opts.push(option);
        }
    }
    if opts.len() > MAX_OPTIONS {
        return Err(value_error(format!(
            "at most {MAX_OPTIONS} --option values"
        )));
    }
    let pick = limited("--pick", pick, MAX_OPTION)?;
    if !pick.is_empty() && !opts.is_empty() && !opts.contains(&pick) {
        return Err(value_error("--pick must be one of the --option values"));
    }
    if !["agent", "owner", "row", "careerbrew"].contains(&source)
        && !(source.starts_with("plugin:") && source.len() > 7)
    {
        return Err(value_error(format!("unknown source {source:?}")));
    }
    let mut out = json!({
        "id": if ident.is_empty() { qid(step, &text) } else { ident.to_owned() },
        "step": step,
        "text": text,
        "options": opts,
        "pick": pick,
        "createdAt": stamp(),
        "recheck": check_recheck(recheck)?,
        "source": source,
        "closed": "",
        "closedAt": "",
    });
    if let Some(steps) = steps.filter(|steps| !steps.is_empty()) {
        out["steps"] = json!(steps);
    }
    Ok(out)
}

pub fn records(root: &Path, day: NaiveDate) -> Result<Vec<Value>> {
    let data = crate::status::data(root, day)?;
    Ok(data
        .get("questions")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|question| {
            field(question, "id")
                .and_then(Value::as_str)
                .is_some_and(|id| !id.is_empty())
        })
        .cloned()
        .collect())
}

/// Edit the complete question array under the day lock, including records the list skips.
pub fn change<T>(
    root: &Path,
    day: NaiveDate,
    f: impl FnOnce(&mut Vec<Value>) -> Result<T>,
) -> Result<T> {
    crate::status::with_day_lock(root, day, || {
        // The list view filters damaged IDs. A write must keep those entries.
        let snapshot = crate::status::data(root, day)?;
        let mut have = snapshot
            .get("questions")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let before = have.clone();
        let out = f(&mut have)?;
        if have != before {
            let latest = crate::status::data(root, day)?;
            if latest.get("questions") != snapshot.get("questions") {
                return Err(crate::value_error(
                    "questions changed during the update. Read the day again and retry",
                ));
            }
            let mut document = json!({"rows": [], "handled": {}});
            if let (Some(target), Some(source)) = (document.as_object_mut(), latest.as_object()) {
                for (key, value) in source {
                    target.insert(key.clone(), value.clone());
                }
            }
            document["questions"] = Value::Array(have);
            crate::status::save_document(root, day, &mut document)?;
        }
        Ok(out)
    })
}

fn days(day: NaiveDate) -> Vec<NaiveDate> {
    (0..=CARRY_DAYS).map(|n| day - Duration::days(n)).collect()
}

fn find(root: &Path, ident: &str, day: NaiveDate) -> Result<Option<(NaiveDate, Value)>> {
    for day in days(day) {
        for question in records(root, day)?.into_iter().rev() {
            if text(field(&question, "id")) == ident {
                return Ok(Some((day, question)));
            }
        }
    }
    Ok(None)
}

/// A replacement belongs to today's row. Copy a carried ask forward so a
/// late writer for yesterday cannot change today's question. The newest
/// record with this ID wins in listed_from, even after it is closed.
pub(crate) fn replace_open(
    root: &Path,
    day: NaiveDate,
    row: &Value,
    document: &mut Value,
) -> Result<bool> {
    let ask = row["needs_you"].as_str().unwrap_or_default();
    let id = row_id(&text(field(row, "step")));
    let Some((home, mut question)) = find(root, &id, day)? else {
        return Ok(false);
    };
    if question["closed"] != "" || question["text"] == ask {
        return Ok(false);
    }
    if ask.is_empty() {
        question["closed"] = json!("the row no longer waits on you");
        question["closedAt"] = json!(stamp());
    } else {
        question["text"] = json!(ask);
    }
    if home == day {
        if let Some(old) = document["questions"]
            .as_array_mut()
            .and_then(|qs| qs.iter_mut().rev().find(|q| q["id"] == id))
        {
            *old = question;
        }
    } else if let Some(qs) = document["questions"].as_array_mut() {
        qs.push(question);
    } else {
        document["questions"] = json!([question]);
    }
    Ok(ask.is_empty())
}

pub fn save(root: &Path, record: &Value, day: NaiveDate, reopen: bool) -> Result<Value> {
    save_record(root, record, day, reopen, false)
}

fn save_record(
    root: &Path,
    record: &Value,
    day: NaiveDate,
    reopen: bool,
    row_ask: bool,
) -> Result<Value> {
    let ident = text(field(record, "id"));
    let found = find(root, &ident, day)?;
    if let Some((found_day, old)) = &found {
        if *found_day == day
            && !text(field(old, "closed")).is_empty()
            && field(old, "text") == field(record, "text")
            && !reopen
        {
            return Ok(old.clone());
        }
    }
    let home = found
        .as_ref()
        .filter(|(_, old)| text(field(old, "closed")).is_empty())
        .map(|(day, _)| *day)
        .unwrap_or(day);
    let mut added = true;
    let replace = |have: &mut Vec<Value>| {
        // A newer update may have committed between the row and this call.
        // Check while holding today's lock, including for a carried question.
        if row_ask
            && !crate::status::stored(root, day)?
                .get(&text(field(record, "step")))
                .is_some_and(|row| row["needs_you"] == record["text"])
        {
            added = false;
            return Ok(record.clone());
        }
        for question in have.iter_mut() {
            if text(field(question, "id")) == ident && text(field(question, "closed")).is_empty() {
                let created = field(question, "createdAt")
                    .and_then(Value::as_str)
                    .filter(|value| !value.is_empty())
                    .map(str::to_owned)
                    .unwrap_or_else(|| text(field(record, "createdAt")));
                let mut replacement = record.clone();
                replacement["createdAt"] = json!(created);
                *question = replacement;
                added = false;
                return Ok(question.clone());
            }
        }
        have.retain(|question| text(field(question, "id")) != ident);
        have.push(record.clone());
        Ok(record.clone())
    };
    let got = if row_ask && home != day {
        crate::status::with_day_lock(root, day, || change(root, home, replace))?
    } else {
        change(root, home, replace)?
    };
    // Only a saved question approves its command: a refused add leaves no mark.
    trust(root, &text(field(record, "recheck")));
    if added {
        emit(
            root,
            "workday.question",
            json!({
                "action": "add",
                "source": text(field(&got, "source")).split(':').next().unwrap_or(""),
                "recheck": kind(&text(field(&got, "recheck"))),
                "options": got.get("options").and_then(Value::as_array).map_or(0, Vec::len),
            }),
        )?;
    }
    Ok(got)
}

#[allow(clippy::too_many_arguments)]
pub fn add(
    root: &Path,
    step: &str,
    text: &str,
    options: Option<&[String]>,
    pick: &str,
    recheck: &str,
    source: &str,
    day: NaiveDate,
) -> Result<Value> {
    let record = record(step, text, options, pick, recheck, source, "", None)?;
    save(root, &record, day, false)
}

pub fn open_records(root: &Path, day: NaiveDate) -> Result<Vec<Value>> {
    listed(root, day, false)
}

pub fn listed(root: &Path, day: NaiveDate, include_closed: bool) -> Result<Vec<Value>> {
    listed_from(day, include_closed, |current| records(root, current))
}

/// List one snapshot using the supplied reader for each carried day.
pub fn listed_from(
    day: NaiveDate,
    include_closed: bool,
    mut read: impl FnMut(NaiveDate) -> Result<Vec<Value>>,
) -> Result<Vec<Value>> {
    let at = crate::now();
    let mut out: Vec<Value> = Vec::new();
    for current in days(day).into_iter().rev() {
        for question in read(current)? {
            let ident = text(field(&question, "id"));
            out.retain(|old| text(field(old, "id")) != ident);
            if include_closed || text(field(&question, "closed")).is_empty() {
                let mut question = question;
                question["day"] = json!(current.format("%Y-%m-%d").to_string());
                question["age"] = json!(age(&text(field(&question, "createdAt")), at));
                out.push(question);
            }
        }
    }
    Ok(out)
}

pub fn close(
    root: &Path,
    ident: &str,
    why: &str,
    day: NaiveDate,
    expected: Option<&Value>,
) -> Result<bool> {
    let at = stamp();
    let targets = expected.map(|_| vec![day]).unwrap_or_else(|| days(day));
    for current in targets {
        let closed = change(root, current, |have| {
            for question in have.iter_mut() {
                if text(field(question, "id")) == ident
                    && text(field(question, "closed")).is_empty()
                {
                    if let Some(expected) = expected {
                        let filtered = expected
                            .as_object()
                            .into_iter()
                            .flatten()
                            .filter(|(key, _)| !["day", "age"].contains(&key.as_str()))
                            .map(|(key, value)| (key.clone(), value.clone()))
                            .collect::<Map<_, _>>();
                        if question.as_object() != Some(&filtered) {
                            return Ok(false);
                        }
                    }
                    question["closed"] = json!(why);
                    question["closedAt"] = json!(at);
                    return Ok(true);
                }
            }
            Ok(false)
        })?;
        if closed {
            emit(root, "workday.question", json!({"action": "close"}))
                .map_err(|error| crate::error(CLOSE_EVENT_ERROR, error.message))?;
            return Ok(true);
        }
    }
    Ok(false)
}

pub fn from_row(root: &Path, row: &Value, day: NaiveDate, reopen: bool) -> Result<()> {
    let step = text(field(row, "step"));
    let ident = row_id(&step);
    let needs_you = text(field(row, "needs_you"));
    if !needs_you.is_empty() {
        let record = record(&step, &needs_you, None, "", "", "row", &ident, None)?;
        save_record(root, &record, day, reopen, true)?;
    } else {
        close_for_row(root, row, day)?;
    }
    Ok(())
}

/// Close the row's ask only while the saved row is still the one written: a
/// newer write may have asked again. The row lock is today's day lock.
fn close_for_row(root: &Path, row: &Value, day: NaiveDate) -> Result<()> {
    let step = text(field(row, "step"));
    let ident = row_id(&step);
    let status = text(field(row, "status"));
    let at = stamp();
    for current in days(day) {
        let close = || {
            change(root, current, |have| {
                let Some(question) = have
                    .iter_mut()
                    .find(|question| text(field(question, "id")) == ident)
                else {
                    return Ok(Some(false));
                };
                if !text(field(question, "closed")).is_empty() {
                    return Ok(None);
                }
                let same = crate::status::stored(root, day)?
                    .get(&step)
                    .is_some_and(|saved| {
                        text(field(saved, "status")) == status
                            && text(field(saved, "needs_you")).is_empty()
                    });
                if !same {
                    return Ok(None);
                }
                question["closed"] = json!("the row no longer waits on you");
                question["closedAt"] = json!(at);
                Ok(Some(true))
            })
        };
        // `change` already holds today's lock for today's records.
        let got = if current == day {
            close()?
        } else {
            crate::status::with_day_lock(root, day, close)?
        };
        match got {
            Some(true) => {
                return emit(root, "workday.question", json!({"action": "close"}))
                    .map_err(|error| crate::error(CLOSE_EVENT_ERROR, error.message));
            }
            Some(false) => {}
            None => break,
        }
    }
    Ok(())
}

pub fn run_verify(command: &str) -> Result<(bool, String)> {
    run_within(command, StdDuration::from_secs(VERIFY_SECONDS))
}

/// The command runs in its own process group, so the limit ends its
/// children too.
fn run_within(command: &str, limit: StdDuration) -> Result<(bool, String)> {
    let argv = editor_argv(command).map_err(|_| value_error("could not split command"))?;
    let child = Command::new(&argv[0])
        .args(&argv[1..])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn();
    let mut child = match child {
        Ok(child) => child,
        Err(error) => {
            let class = if error.kind() == std::io::ErrorKind::NotFound {
                "FileNotFoundError"
            } else {
                "OSError"
            };
            return Ok((false, format!("could not start ({class})")));
        }
    };
    let timed_out = child.wait_timeout(crate::wait_limit(limit))?.is_none();
    if timed_out {
        let group = rustix::process::Pid::from_child(&child);
        let _ = rustix::process::kill_process_group(group, rustix::process::Signal::KILL);
        child.kill()?;
    }
    let status = child.wait()?;
    if timed_out {
        return Ok((false, format!("timed out after {} s", limit.as_secs())));
    }
    Ok((
        status.success(),
        if status.success() {
            String::new()
        } else {
            status.code().map_or_else(
                || format!("exit -{}", status.signal().unwrap_or(1)),
                |code| format!("exit {code}"),
            )
        },
    ))
}

pub fn check_one(
    root: &Path,
    question: &Value,
    provider: &dyn RecheckProvider,
    deadline: Option<f64>,
) -> Result<(String, String)> {
    check_within(root, question, provider, deadline, None)
}

/// Leave a question open without starting another command once time runs out.
pub fn check_until(
    root: &Path,
    question: &Value,
    provider: &dyn RecheckProvider,
    until: Instant,
) -> Result<(String, String)> {
    let left = until.saturating_duration_since(Instant::now());
    check_within(
        root,
        question,
        provider,
        Some(left.as_secs_f64()),
        Some(left),
    )
}

/// `check_one`, where `left` is the time that a sweep still has for a command.
fn check_within(
    root: &Path,
    question: &Value,
    provider: &dyn RecheckProvider,
    deadline: Option<f64>,
    left: Option<StdDuration>,
) -> Result<(String, String)> {
    let full = StdDuration::from_secs(VERIFY_SECONDS);
    let cut = left.filter(|left| *left < full);
    let recheck = text(field(question, "recheck"));
    let expired = left.is_some_and(|remaining| remaining.is_zero());
    match kind(&recheck).as_str() {
        "none" => Ok(("open".into(), "no recheck: close it by hand".into())),
        "url" => {
            let source = text(field(question, "source"));
            if !expired && (!source.starts_with("plugin:") || provider.may_run(root, &source)?) {
                if let Some(found) = provider.link_pr(root, question, deadline)? {
                    return Ok(found);
                }
            }
            Ok((
                "agent".into(),
                "an agent checks the link, then closes the item when it is done".into(),
            ))
        }
        _ if expired => Ok(("unknown".into(), NOT_CHECKED.into())),
        "signin" => {
            let settings = crate::read_yaml(root, "settings.yaml", json!({}))?;
            let command = text(field(&settings, "work_signin_probe"));
            if command.trim().is_empty() {
                return Ok(("unknown".into(), "no work_signin_probe set".into()));
            }
            let (ok, why) = match cut {
                Some(limit) => run_within(&command, limit)?,
                None => provider.signin(root, &command)?,
            };
            if cut.is_some() && why.starts_with("timed out") {
                return Ok(("unknown".into(), NOT_CHECKED.into()));
            }
            Ok(if ok {
                ("closed".into(), "signed in".into())
            } else {
                ("open".into(), why)
            })
        }
        _ => {
            let source = text(field(question, "source"));
            if source.starts_with("plugin:") && !provider.may_run(root, &source)? {
                return Ok(("unknown".into(), "the recheck comes from a plugin that may not run commands: careerbrew plugin add <src> --allow-exec".into()));
            }
            if kind(&recheck) == "review-pr" {
                let url = match review_pr_url(&recheck) {
                    Ok(url) => url,
                    Err(_) => {
                        return Ok(("unknown".into(), "review recheck: invalid PR link".into()))
                    }
                };
                return provider.review_pr(root, &url, deadline);
            }
            if !trusted(root, &recheck) {
                return Ok((
                    "unknown".into(),
                    "no yes for this command on this machine (saved before the update, or on another machine): run careerbrew day question recheck at a terminal".into(),
                ));
            }
            let (ok, why) = run_within(&recheck, cut.unwrap_or(full))?;
            if cut.is_some() && why.starts_with("timed out") {
                Ok(("unknown".into(), NOT_CHECKED.into()))
            } else if ok {
                Ok(("open".into(), "recheck: still open".into()))
            } else if why.starts_with("exit ") {
                Ok(("closed".into(), format!("recheck: closed ({why})")))
            } else {
                Ok(("unknown".into(), format!("recheck {why}")))
            }
        }
    }
}

pub fn public(question: &Value) -> Value {
    let mut out = Map::new();
    for key in PUBLIC.iter().chain(["age", "state", "why"].iter()) {
        if let Some(value) = question.get(*key) {
            out.insert((*key).to_owned(), value.clone());
        }
    }
    if !matches!(
        text(out.get("closed")).as_str(),
        "" | "answered" | "already done"
    ) {
        out.insert("closed".into(), json!("closed"));
    }
    if text(out.get("source")).starts_with("plugin:") {
        out.insert("source".into(), json!("plugin"));
    }
    out.insert(
        "recheck".into(),
        json!(kind(&text(field(question, "recheck")))),
    );
    out.insert(
        "options".into(),
        json!(question
            .get("options")
            .and_then(Value::as_array)
            .map_or(0, Vec::len)),
    );
    Value::Object(out)
}

pub fn quiet_question(root: &Path, step: &str, day: &str, today: &str) -> Result<bool> {
    let Some(ident) = step.strip_prefix("session:") else {
        return Ok(false);
    };
    let state = careerbrew_sessions::sessions::load(root)
        .map_err(|error| crate::error(error.class, error.message))?;
    let matches = state
        .get("sessions")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|session| text(field(session, "id")) == ident && text(field(session, "day")) == day)
        .collect::<Vec<_>>();
    if matches.len() != 1 {
        return Ok(false);
    }
    let project = text(field(matches[0], "project"));
    let records = careerbrew_projects::projects::load(root)?;
    let Some(record) = records.get(&project) else {
        return Ok(false);
    };
    let today = crate::day(today)?;
    Ok(field(record, "quiet_until")
        .and_then(Value::as_str)
        .and_then(|value| chrono::NaiveDate::parse_from_str(value, "%Y-%m-%d").ok())
        .is_some_and(|until| today < until))
}

pub fn recheck(root: &Path, day: NaiveDate, provider: &dyn RecheckProvider) -> Result<Value> {
    recheck_records(root, day, provider, open_records(root, day)?)
}

/// Recheck the exact snapshot a caller validated before taking any write path.
pub fn recheck_records(
    root: &Path,
    day: NaiveDate,
    provider: &dyn RecheckProvider,
    open: Vec<Value>,
) -> Result<Value> {
    let mut ask = Vec::new();
    let mut dropped = Vec::new();
    let mut deferred = Vec::new();
    for question in open {
        if quiet_question(
            root,
            &text(field(&question, "step")),
            &text(field(&question, "day")),
            &day.format("%Y-%m-%d").to_string(),
        )? {
            deferred.push(text(field(&question, "id")));
            continue;
        }
        let (state, why) = check_one(root, &question, provider, None)?;
        if state == "closed" {
            // A GitHub read takes time: the answer closes only the question
            // that it was read for.
            let checked = kind(&text(field(&question, "recheck")));
            let is_review = checked == "review-pr" || checked == "url";
            let expected = if is_review { Some(&question) } else { None };
            let question_day = crate::day(&text(field(&question, "day")))?;
            let closed = close(
                root,
                &text(field(&question, "id")),
                &why,
                question_day,
                expected,
            )?;
            if is_review && !closed {
                let mut changed = question;
                changed["state"] = json!("unknown");
                changed["why"] = json!("review recheck: question changed");
                ask.push(changed);
                continue;
            }
            dropped.push(json!({"id": question["id"], "step": question["step"], "age": question["age"], "why": why}));
        } else {
            let mut question = question;
            question["state"] = json!(state);
            question["why"] = json!(why);
            ask.push(question);
        }
    }
    let agent = ask
        .iter()
        .filter(|question| text(field(question, "state")) == "agent")
        .map(|question| text(field(question, "id")))
        .collect::<Vec<_>>();
    let unknown = ask
        .iter()
        .filter(|question| text(field(question, "state")) == "unknown")
        .count();
    let out = json!({"checked": ask.len() + dropped.len(), "ask": ask, "dropped": dropped, "agent": agent, "deferred": deferred});
    emit(
        root,
        "workday.recheck",
        json!({
            "checked": out["checked"], "ask": out["ask"].as_array().map_or(0, Vec::len),
            "dropped": out["dropped"].as_array().map_or(0, Vec::len),
            "agent": out["agent"].as_array().map_or(0, Vec::len), "unknown": unknown,
        }),
    )?;
    Ok(out)
}
