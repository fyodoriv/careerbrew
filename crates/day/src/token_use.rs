//! Tokens a `/work` day used, counted from local agent chats (US-137).
//!
//! Read-only: it reads Claude Code and Codex chat files and sends nothing.
//! No chat text can reach a result: a [`Report`] holds numbers, dates and the
//! step names of careerbrew's own day records. Chat text only selects among
//! those names.

use chrono::{DateTime, FixedOffset, NaiveDate};
use chrono_tz::Tz;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// What the report reads.
pub struct Input {
    /// Claude Code's `projects` folder.
    pub claude: PathBuf,
    /// Codex's `sessions` folder.
    pub codex: PathBuf,
    /// Each day with work-day rows: its step names and how many are done.
    pub days: BTreeMap<NaiveDate, DayRecord>,
    /// The chat ids `work session open` recorded.
    pub sessions: BTreeSet<String>,
    /// The first day to count.
    pub since: NaiveDate,
    /// The owner's named zone: a chat time is UTC, and the offset of each
    /// time follows that zone's clock changes.
    pub zone: Tz,
}

#[derive(Debug, Default, Clone)]
pub struct DayRecord {
    pub steps: BTreeSet<String>,
    pub done: u64,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Count {
    pub new_input: u64,
    pub cached_input: u64,
    pub output: u64,
    pub calls: u64,
}

impl Count {
    pub fn new_tokens(self) -> u64 {
        self.new_input + self.output
    }

    fn add(&mut self, other: Count) {
        self.new_input += other.new_input;
        self.cached_input += other.cached_input;
        self.output += other.output;
        self.calls += other.calls;
    }

    fn json(self) -> Value {
        json!({"new_input": self.new_input, "cached_input": self.cached_input,
               "output": self.output, "calls": self.calls})
    }
}

/// One `/work` day.
#[derive(Debug, Default)]
pub struct Day {
    pub main: Count,
    /// By step name, from the day's records.
    pub steps: BTreeMap<String, Count>,
    /// Project sessions, numbered in the order they first spoke that day.
    pub sessions: Vec<Count>,
    /// Subagents that name no step.
    pub other: Count,
    pub steps_done: u64,
}

impl Day {
    pub fn total(&self) -> Count {
        let mut total = self.main;
        for count in self.steps.values().chain(&self.sessions) {
            total.add(*count);
        }
        total.add(self.other);
        total
    }
}

#[derive(Debug, Default)]
pub struct Report {
    pub days: BTreeMap<NaiveDate, Day>,
    incomplete: usize,
    cut_starts: BTreeSet<NaiveDate>,
    starts: Vec<(NaiveDate, u64)>,
    registered: usize,
    missing: usize,
    strict_incomplete: bool,
}

impl Report {
    /// Initial input context of each work chat, counting cached input once.
    pub fn median_start(&self, through: NaiveDate) -> Option<u64> {
        if self.strict_incomplete || self.cut_starts.range(..=through).next().is_some() {
            return None;
        }
        self.start_value(through)
    }

    /// Only work measure accepts gaps in the dated session register.
    pub fn measured_start(&self, through: NaiveDate) -> (usize, Result<u64, &'static str>) {
        let missing = self.missing;
        if missing * 10 > self.registered {
            return (
                missing,
                Err("more than 10% of registered chats are missing or unreadable"),
            );
        }
        if self.cut_starts.range(..=through).next().is_some() {
            return (missing, Err("incomplete first call"));
        }
        (
            missing,
            self.start_value(through)
                .ok_or("no readable work starts in this period"),
        )
    }

    fn start_value(&self, through: NaiveDate) -> Option<u64> {
        median(
            self.starts
                .iter()
                .filter(|(date, _)| *date <= through)
                .map(|(_, tokens)| *tokens)
                .collect(),
        )
    }
}

/// The oldest day any answer reads, counted back from today.
pub const MAX_DAYS: u64 = 90;
/// The days read before a change date, to find five work days.
const BEFORE_CHANGE: u64 = 30;

/// The first day to read: `days` back from today, and far enough to reach the
/// days before `change`. None when `change` is outside the last `MAX_DAYS`.
pub fn first_day(today: NaiveDate, days: u64, change: Option<NaiveDate>) -> Option<NaiveDate> {
    let since = today - chrono::Days::new(days.saturating_sub(1));
    let Some(change) = change else {
        return Some(since);
    };
    let oldest = today - chrono::Days::new(MAX_DAYS - 1);
    (oldest..=today)
        .contains(&change)
        .then(|| since.min((change - chrono::Days::new(BEFORE_CHANGE)).max(oldest)))
}

/// Replaces each step name, to redact the owner's words before any answer.
/// Names that become equal are added together.
pub fn rename_steps(report: &mut Report, name: impl Fn(&str) -> String) {
    for day in report.days.values_mut() {
        for (step, count) in std::mem::take(&mut day.steps) {
            day.steps.entry(name(&step)).or_default().add(count);
        }
    }
}

/// The middle value; the mean of the two middle ones for an even count.
pub fn median(mut values: Vec<u64>) -> Option<u64> {
    values.sort_unstable();
    let middle = values.len() / 2;
    match values.len() {
        0 => None,
        n if n % 2 == 1 => Some(values[middle]),
        _ => Some((values[middle - 1] + values[middle]) / 2),
    }
}

/// The medians of up to five `/work` days before and after `change`. The day
/// of the change counts on neither side.
pub fn around(report: &Report, change: NaiveDate) -> (Option<u64>, usize, Option<u64>, usize) {
    let new = |day: &Day| day.total().new_tokens();
    let before: Vec<u64> = report
        .days
        .range(..change)
        .rev()
        .take(5)
        .map(|(_, d)| new(d))
        .collect();
    let after: Vec<u64> = report
        .days
        .range(change.succ_opt().unwrap_or(change)..)
        .take(5)
        .map(|(_, d)| new(d))
        .collect();
    let (b, a) = (before.len(), after.len());
    (median(before), b, median(after), a)
}

// ---------- reading one chat ----------

struct Call {
    id: String,
    day: NaiveDate,
    count: Count,
}

#[derive(Default)]
struct Chat {
    id: String,
    nontext: bool,
    incomplete: bool,
    cut_starts: BTreeSet<NaiveDate>,
    /// The chat that started this one, for a subagent.
    parent: String,
    calls: Vec<Call>,
    /// Days the chat ran `/work`.
    work_days: BTreeSet<NaiveDate>,
    /// Its first message carries the project-session contract.
    briefed: bool,
    /// The text that may name a step: the description and the first message.
    brief: String,
    first: Option<DateTime<FixedOffset>>,
}

/// The message text of a user line, without tool results.
fn said(content: &Value) -> String {
    match content {
        Value::String(text) => text.clone(),
        Value::Array(parts) => parts
            .iter()
            .filter(|part| part["type"] == "text" || part["type"] == "input_text")
            .filter_map(|part| part["text"].as_str())
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    }
}

/// The words that start `/work` in a Codex message.
const CODEX_WORK: [&str; 4] = [
    "/work",
    "$work",
    "$careerbrew-work-day",
    "$agentbrew-command-work",
];

/// The owner started `/work`. Claude Code writes a command tag at the start of
/// the message; a tag quoted further down is only text.
fn starts_work(text: &str, codex: bool) -> bool {
    let text = text.trim_start();
    if codex {
        let first = text.split_whitespace().next().unwrap_or_default();
        return CODEX_WORK.contains(&first);
    }
    (text.starts_with("<command-name>") || text.starts_with("<command-message>"))
        && text.contains("<command-name>/work</command-name>")
}

fn contract(text: &str) -> bool {
    text.contains("careerbrew work session ask") && text.contains("careerbrew work session handoff")
}

struct Reader<'a> {
    input: &'a Input,
    chat: Chat,
    last_day: Option<NaiveDate>,
    damage_since_timestamp: bool,
    /// Codex: the first `session_meta` names this chat. Later ones are the
    /// copied history of a parent.
    named: bool,
    /// Claude repeats one message on several lines; keep its largest counts.
    seen: HashMap<String, usize>,
    spoke: bool,
    /// Codex: the last running total, to skip a repeated token event.
    total: u64,
}

impl Reader<'_> {
    fn damaged_row(&mut self) {
        self.chat.incomplete = true;
        self.damage_since_timestamp = true;
        if let Some(day) = self.last_day {
            if !self.chat.calls.iter().any(|call| call.day == day) {
                self.chat.cut_starts.insert(day);
            }
        }
    }

    fn day(&mut self, line: &Value) -> Option<NaiveDate> {
        let at = careerbrew_vault::clock::aware_at(line["timestamp"].as_str()?)?;
        let at = at.with_timezone(&self.input.zone);
        let fixed = at.fixed_offset();
        self.chat.first = Some(self.chat.first.map_or(fixed, |first| first.min(fixed)));
        let day = at.date_naive();
        // An undated cut between days can hide the first call of the next day.
        if self.damage_since_timestamp
            && self.last_day != Some(day)
            && !self.chat.calls.iter().any(|call| call.day == day)
        {
            self.chat.cut_starts.insert(day);
        }
        self.damage_since_timestamp = false;
        self.last_day = Some(day);
        Some(day)
    }

    fn message(&mut self, day: NaiveDate, text: &str, codex: bool) {
        if text.is_empty() {
            return;
        }
        if starts_work(text, codex) {
            self.chat.work_days.insert(day);
        }
        if !self.spoke {
            self.spoke = true;
            self.chat.briefed = contract(text);
            self.chat.brief.push_str(text);
        }
    }

    fn claude(&mut self, line: &Value) {
        let Some(day) = self.day(line) else {
            return;
        };
        let message = &line["message"];
        let content = &message["content"];
        match line["type"].as_str() {
            Some("assistant") => {
                let usage = &message["usage"];
                let n = |key: &str| usage[key].as_u64().unwrap_or(0);
                // A `<synthetic>` API-error row has no usage: it is no call.
                let used = n("input_tokens")
                    + n("cache_creation_input_tokens")
                    + n("cache_read_input_tokens")
                    + n("output_tokens");
                if let (Some(id), true) = (message["id"].as_str(), used > 0) {
                    let count = Count {
                        new_input: n("input_tokens") + n("cache_creation_input_tokens"),
                        cached_input: n("cache_read_input_tokens"),
                        output: n("output_tokens"),
                        calls: 1,
                    };
                    match self.seen.get(id) {
                        Some(&at) => {
                            let kept = &mut self.chat.calls[at].count;
                            kept.new_input = kept.new_input.max(count.new_input);
                            kept.cached_input = kept.cached_input.max(count.cached_input);
                            kept.output = kept.output.max(count.output);
                        }
                        None => {
                            self.seen.insert(id.to_owned(), self.chat.calls.len());
                            self.chat.calls.push(Call {
                                id: id.to_owned(),
                                day,
                                count,
                            });
                        }
                    }
                }
                for part in content.as_array().into_iter().flatten() {
                    let skill = part["input"]["skill"].as_str();
                    if part["type"] == "tool_use"
                        && part["name"] == "Skill"
                        && matches!(skill, Some("work" | "careerbrew-work-day"))
                    {
                        self.chat.work_days.insert(day);
                    }
                }
            }
            Some("user") if line["isMeta"] != true => self.message(day, &said(content), false),
            _ => {}
        }
    }

    fn codex(&mut self, line: &Value) {
        let payload = &line["payload"];
        if line["type"] == "session_meta" {
            if std::mem::replace(&mut self.named, true) {
                return;
            }
            if let Some(id) = payload["id"].as_str() {
                self.chat.id = id.to_owned();
            }
            if let Some(parent) =
                payload["source"]["subagent"]["thread_spawn"]["parent_thread_id"].as_str()
            {
                self.chat.parent = parent.to_owned();
            }
            return;
        }
        let Some(day) = self.day(line) else {
            return;
        };
        match payload["type"].as_str() {
            Some("token_count") => {
                let info = &payload["info"];
                let total = info["total_token_usage"]["total_tokens"]
                    .as_u64()
                    .unwrap_or(0);
                let last = &info["last_token_usage"];
                if !last.is_object() || total == self.total {
                    return;
                }
                self.total = total;
                let n = |key: &str| last[key].as_u64().unwrap_or(0);
                let cached = n("cached_input_tokens");
                let count = Count {
                    new_input: n("input_tokens").saturating_sub(cached),
                    cached_input: cached,
                    output: n("output_tokens"),
                    calls: 1,
                };
                let id = format!("{}:{total}", self.chat.id);
                self.chat.calls.push(Call { id, day, count });
            }
            Some("message") if payload["role"] == "user" => {
                let text = said(&payload["content"]);
                // Codex puts the host's context in user messages too.
                if !text.trim_start().starts_with('<') && !text.starts_with("# AGENTS.md") {
                    self.message(day, &text, true);
                }
            }
            _ => {}
        }
    }
}

/// A line is parsed only when it can hold a count, a message or a skill.
const MARKS: [&str; 4] = [
    "\"usage\"",
    "\"user\"",
    "\"session_meta\"",
    "\"token_count\"",
];

fn read_chat(input: &Input, path: &Path, codex: bool) -> Option<Chat> {
    let file = std::fs::File::open(path).ok()?;
    let mut reader = Reader {
        input,
        chat: Chat {
            id: path.file_stem()?.to_string_lossy().into_owned(),
            ..Chat::default()
        },
        named: false,
        last_day: None,
        damage_since_timestamp: false,
        seen: HashMap::new(),
        spoke: false,
        total: 0,
    };
    let mut lines = BufReader::new(file);
    let mut has_text = false;
    let mut bytes = Vec::new();
    loop {
        bytes.clear();
        match lines.read_until(b'\n', &mut bytes) {
            Ok(0) => break,
            Ok(_) => {}
            Err(_) => {
                reader.damaged_row();
                break;
            }
        }
        let Ok(text) = std::str::from_utf8(&bytes) else {
            reader.damaged_row();
            continue;
        };
        if text.trim().is_empty() {
            continue;
        }
        has_text = true;
        if !MARKS.iter().any(|mark| text.contains(mark)) {
            if !text.trim_end().ends_with('}')
                && serde_json::from_str::<serde::de::IgnoredAny>(text).is_err()
            {
                reader.damaged_row();
            }
            continue;
        }
        let Ok(line) = serde_json::from_str::<Value>(text) else {
            reader.damaged_row();
            continue;
        };
        if codex {
            reader.codex(&line);
        } else {
            reader.claude(&line);
        }
    }
    reader.chat.nontext = reader.chat.incomplete && !has_text;
    Some(reader.chat)
}

// An unreadable registered log already contributes through its absent chat ID.
fn registered_log(input: &Input, path: &Path, codex: bool) -> bool {
    let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
        return false;
    };
    if codex {
        input.sessions.iter().any(|id| stem.ends_with(id.as_str()))
    } else {
        input.sessions.contains(stem)
    }
}

/// Every `.jsonl` file under `dir` written on or after `since`, sorted.
/// A link is not followed.
fn files(dir: &Path, since: SystemTime, depth: u8, out: &mut Vec<PathBuf>) -> usize {
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(error) => return usize::from(error.kind() != std::io::ErrorKind::NotFound),
    };
    let mut unreadable = 0;
    let mut entries: Vec<_> = entries
        .filter_map(|entry| {
            if entry.is_err() {
                unreadable += 1;
            }
            entry.ok()
        })
        .collect();
    entries.sort_by_key(std::fs::DirEntry::file_name);
    for entry in entries {
        let Ok(kind) = entry.file_type() else {
            unreadable += 1;
            continue;
        };
        let path = entry.path();
        if kind.is_dir() && depth > 0 {
            unreadable += files(&path, since, depth - 1, out);
        } else if kind.is_file() && path.extension().is_some_and(|ext| ext == "jsonl") {
            match entry.metadata().and_then(|meta| meta.modified()) {
                Ok(at) if at >= since => out.push(path),
                Ok(_) => {}
                Err(_) => unreadable += 1,
            }
        }
    }
    unreadable
}

/// Claude keeps a chat's subagents in `<chat>/subagents/`.
fn claude_parent(path: &Path) -> Option<String> {
    let mut at = path.parent()?;
    while at.file_name()? != "subagents" {
        at = at.parent()?;
    }
    Some(at.parent()?.file_name()?.to_string_lossy().into_owned())
}

/// The step a subagent ran, among the names the day recorded. The longest
/// name wins. A `/name` counts only as a whole word.
fn step_of<'a>(brief: &str, steps: &'a BTreeSet<String>) -> Option<&'a String> {
    let part = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | ':');
    steps
        .iter()
        .filter(|step| {
            brief.contains(&format!("careerbrew day update {step} "))
                || brief.match_indices(step.as_str()).any(|(at, found)| {
                    step.starts_with('/')
                        && !brief[..at].chars().next_back().is_some_and(part)
                        && !brief[at + found.len()..].chars().next().is_some_and(part)
                })
        })
        .max_by_key(|step| step.len())
}

#[derive(Clone, Copy, PartialEq)]
enum Role {
    Main,
    Session,
    Subagent,
}

/// Reads the chats and counts each `/work` day.
pub fn report(input: &Input) -> Report {
    // A chat file written before the first day holds no call of a counted day.
    let since = input
        .since
        .pred_opt()
        .and_then(|day| day.and_hms_opt(0, 0, 0))
        .and_then(|at| u64::try_from(at.and_utc().timestamp()).ok())
        .map_or(SystemTime::UNIX_EPOCH, |secs| {
            SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(secs)
        });
    let mut chats = Vec::new();
    let mut paths = Vec::new();
    let mut scan_errors = files(&input.claude, since, 5, &mut paths);
    let mut open_errors = 0;
    let mut unmatched = 0;
    let mut read = |path: &Path, codex| {
        let chat = read_chat(input, path, codex);
        if chat.is_none() {
            open_errors += 1;
        }
        if chat.as_ref().is_none_or(|c| c.nontext) && !registered_log(input, path, codex) {
            unmatched += 1;
        }
        chat
    };
    for path in paths {
        let Some(mut chat) = read(&path, false) else {
            continue;
        };
        if let Some(parent) = claude_parent(&path) {
            chat.parent = parent;
            let meta = std::fs::read_to_string(path.with_extension("meta.json"));
            if let Some(words) = meta
                .ok()
                .and_then(|text| serde_json::from_str::<Value>(&text).ok())
                .and_then(|meta| meta["description"].as_str().map(str::to_owned))
            {
                chat.brief = format!("{words}\n{}", chat.brief);
            }
        }
        chats.push(chat);
    }
    let mut paths = Vec::new();
    scan_errors += files(&input.codex, since, 4, &mut paths);
    for path in paths {
        if let Some(chat) = read(&path, true) {
            chats.push(chat);
        }
    }
    let mut report = count(input, chats);
    report.incomplete += scan_errors + open_errors;
    report.strict_incomplete |= scan_errors + open_errors > 0;
    report.missing += scan_errors + unmatched;
    report
}

fn count(input: &Input, mut chats: Vec<Chat>) -> Report {
    chats.sort_by(|a, b| (a.first, &a.id).cmp(&(b.first, &b.id)));
    let mut roles: HashMap<&str, Role> = HashMap::new();
    let mut work_days: BTreeSet<NaiveDate> = input.days.keys().copied().collect();
    for chat in chats.iter().filter(|chat| chat.parent.is_empty()) {
        let role = if input.sessions.contains(&chat.id) || chat.briefed {
            Role::Session
        } else if !chat.work_days.is_empty() {
            work_days.extend(&chat.work_days);
            Role::Main
        } else {
            continue;
        };
        roles.insert(&chat.id, role);
    }
    work_days.retain(|day| *day >= input.since);

    let mut days: BTreeMap<NaiveDate, Day> = BTreeMap::new();
    let mut starts = Vec::new();
    let mut incomplete = 0;
    let mut cut_starts = BTreeSet::new();
    // Keep damaged rows in work tokens. Measurement needs a readable log per ID.
    let mut missing = input.sessions.iter().collect::<BTreeSet<_>>();
    let mut absent = missing.clone();
    for chat in &chats {
        absent.remove(&chat.id);
        if !chat.nontext {
            missing.remove(&chat.id);
        }
    }
    let strict_incomplete = !absent.is_empty();
    let missing = missing.len();
    // A resumed or forked chat copies its history: count each call once.
    let mut counted: HashSet<&str> = HashSet::new();
    let mut numbers: HashMap<(NaiveDate, &str), usize> = HashMap::new();
    let nothing = BTreeSet::new();
    for chat in &chats {
        // The top chat above a subagent decides whether it is work.
        let mut top = chat.id.as_str();
        let mut up = chat.parent.as_str();
        for _ in 0..8 {
            if up.is_empty() {
                break;
            }
            top = up;
            up = chats
                .iter()
                .find(|other| other.id == up)
                .map_or("", |other| other.parent.as_str());
        }
        let Some(&role) = roles.get(top) else {
            continue;
        };
        incomplete += usize::from(chat.incomplete);
        if role == Role::Main && chat.parent.is_empty() {
            for date in &chat.work_days {
                if *date < input.since {
                    continue;
                }
                if chat.cut_starts.contains(date) {
                    cut_starts.insert(*date);
                } else if let Some(call) = chat.calls.iter().find(|call| call.day == *date) {
                    starts.push((*date, call.count.new_input + call.count.cached_input));
                }
            }
        }
        let role = match role {
            // A session's own subagents count in that session.
            Role::Session => Role::Session,
            Role::Main if !chat.parent.is_empty() => Role::Subagent,
            other => other,
        };
        for call in chat.calls.iter().filter(|c| work_days.contains(&c.day)) {
            if !counted.insert(&call.id) {
                continue;
            }
            let steps = input.days.get(&call.day).map_or(&nothing, |d| &d.steps);
            let day = days.entry(call.day).or_default();
            match role {
                Role::Main => day.main.add(call.count),
                Role::Session => {
                    let at = *numbers.entry((call.day, top)).or_insert_with(|| {
                        day.sessions.push(Count::default());
                        day.sessions.len() - 1
                    });
                    day.sessions[at].add(call.count);
                }
                Role::Subagent => match step_of(&chat.brief, steps) {
                    Some(step) => day.steps.entry(step.clone()).or_default().add(call.count),
                    None => day.other.add(call.count),
                },
            }
        }
    }
    for (date, day) in &mut days {
        day.steps_done = input.days.get(date).map_or(0, |d| d.done);
    }

    Report {
        days,
        incomplete,
        cut_starts,
        starts,
        registered: input.sessions.len(),
        missing,
        strict_incomplete,
    }
}

fn change_percent(before: u64, after: u64) -> Option<f64> {
    (before > 0).then(|| ((after as f64 - before as f64) / before as f64 * 1000.0).round() / 10.0)
}

fn median_new(report: &Report) -> Option<u64> {
    median(
        report
            .days
            .values()
            .map(|d| d.total().new_tokens())
            .collect(),
    )
}

/// The `--json` answer.
pub fn json_report(report: &Report, change: Option<NaiveDate>) -> Value {
    let days: Vec<Value> = report
        .days
        .iter()
        .map(|(date, day)| {
            let steps: serde_json::Map<String, Value> = day
                .steps
                .iter()
                .map(|(name, count)| (name.clone(), count.json()))
                .collect();
            json!({
                "date": date.to_string(),
                "total": day.total().json(),
                "new_tokens": day.total().new_tokens(),
                "main": day.main.json(),
                "steps": steps,
                "sessions": day.sessions.iter().map(|c| c.json()).collect::<Vec<_>>(),
                "other_agents": day.other.json(),
                "steps_done": day.steps_done,
            })
        })
        .collect();
    let mut out = json!({"days": days, "median_new_tokens": median_new(report), "incomplete_chats": report.incomplete});
    if let Some(change) = change {
        let (before, before_days, after, after_days) = around(report, change);
        out["change"] = json!({
            "day": change.to_string(),
            "median_before": before, "days_before": before_days,
            "median_after": after, "days_after": after_days,
            "change_percent": before.zip(after).and_then(|(b, a)| change_percent(b, a)),
        });
    }
    out
}

/// The terminal answer.
pub fn text_report(report: &Report, change: Option<NaiveDate>) -> String {
    let warning = match report.incomplete {
        0 => String::new(),
        1 => "1 chat or folder could not be read completely. Counts may be low.\n".to_owned(),
        n => format!("{n} chats or folders could not be read completely. Counts may be low.\n"),
    };
    let Some(middle) = median_new(report) else {
        if !warning.is_empty() {
            return format!("no data: no readable /work calls in these days\n{warning}");
        }
        return "no data: no /work chat on this machine in these days\n".to_owned();
    };
    let row = |name: &str, c: Count| {
        format!(
            "  {name}: new input {}, cached input {}, output {}, calls {}\n",
            c.new_input, c.cached_input, c.output, c.calls
        )
    };
    let mut text = String::new();
    for (date, day) in &report.days {
        text.push_str(&format!(
            "{date}: {} new tokens, {} step(s) done\n",
            day.total().new_tokens(),
            day.steps_done
        ));
        text.push_str(&row("main session", day.main));
        for (step, count) in &day.steps {
            text.push_str(&row(&format!("step {step}"), *count));
        }
        for (at, count) in day.sessions.iter().enumerate() {
            text.push_str(&row(&format!("project session {}", at + 1), *count));
        }
        if day.other.calls > 0 {
            text.push_str(&row("other agents", day.other));
        }
        text.push_str(&row("total", day.total()));
    }
    text.push_str(&format!(
        "median new tokens a /work day: {middle} ({} day(s))\n",
        report.days.len()
    ));
    if let Some(change) = change {
        let (before, before_days, after, after_days) = around(report, change);
        match before.zip(after) {
            Some((b, a)) => {
                let percent =
                    change_percent(b, a).map_or_else(String::new, |p| format!(" ({p:+}%)"));
                text.push_str(&format!(
                    "around {change}: median {b} before ({before_days} day(s)), {a} after ({after_days} day(s)){percent}\n"
                ));
            }
            None => text.push_str(&format!(
                "around {change}: no data ({before_days} day(s) before, {after_days} after)\n"
            )),
        }
    }
    text.push_str(&warning);
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECRET: &str = "zebrafinch";

    fn day(text: &str) -> NaiveDate {
        text.parse().expect("a date")
    }

    fn write(path: &Path, lines: &[Value]) {
        std::fs::create_dir_all(path.parent().expect("a parent")).expect("a folder");
        let text: Vec<String> = lines.iter().map(Value::to_string).collect();
        std::fs::write(path, text.join("\n") + "\n").expect("a chat file");
    }

    fn user(at: &str, text: &str) -> Value {
        json!({"type": "user", "timestamp": at, "message": {"role": "user", "content": text}})
    }

    fn said_by_model(at: &str, id: &str, input: u64, output: u64, content: Value) -> Value {
        json!({"type": "assistant", "timestamp": at, "message": {
            "id": id, "content": content,
            "usage": {"input_tokens": input, "cache_creation_input_tokens": 1,
                      "cache_read_input_tokens": 1000, "output_tokens": output}}})
    }

    fn shell(command: &str) -> Value {
        json!([{"type": "tool_use", "id": "t", "name": "Bash", "input": {"command": command}}])
    }

    fn command() -> Value {
        shell(&format!("gh pr checks {SECRET}"))
    }

    fn input(root: &Path) -> Input {
        let mut days = BTreeMap::new();
        days.insert(
            day("2026-05-04"),
            DayRecord {
                steps: ["/standup".to_owned(), "/stand".to_owned()].into(),
                done: 2,
            },
        );
        Input {
            claude: root.join("claude"),
            codex: root.join("codex"),
            days,
            sessions: ["project-chat".to_owned()].into(),
            since: day("2026-01-01"),
            zone: Tz::UTC,
        }
    }

    /// A day with a main chat, a step, another agent, a project session, a
    /// Codex session and a chat that is not work. Every text holds `SECRET`.
    fn home() -> tempfile::TempDir {
        let temp = tempfile::tempdir().expect("a folder");
        let at = "2026-05-04T09:00:00Z";
        let project = temp.path().join("claude").join(SECRET);
        write(
            &project.join("main-chat.jsonl"),
            &[
                user(at, "<command-name>/work</command-name>"),
                said_by_model(at, "m1", 10, 2, command()),
                // The same message again, with a larger output.
                said_by_model(at, "m1", 10, 5, json!([{"type": "text", "text": SECRET}])),
                json!({"type": "assistant", "timestamp": at, "message": {
                    "id": "error", "model": "<synthetic>", "content": [],
                    "usage": {"input_tokens": 0, "output_tokens": 0}}}),
            ],
        );
        let agents = project.join("main-chat/subagents");
        write(
            &agents.join("agent-a.jsonl"),
            &[
                user(at, &format!("run /standup for {SECRET}")),
                said_by_model(at, "a1", 20, 3, command()),
            ],
        );
        write(
            &agents.join("workflows/w/agent-b.jsonl"),
            &[user(at, SECRET), said_by_model(at, "b1", 30, 4, json!([]))],
        );
        write(
            &project.join("project-chat.jsonl"),
            &[
                user(at, SECRET),
                said_by_model(at, "p1", 40, 5, json!([])),
                // A copy of the main chat's call, as a fork keeps it.
                said_by_model(at, "m1", 10, 5, json!([])),
            ],
        );
        write(
            &project.join("dev-chat.jsonl"),
            &[
                user(at, SECRET),
                user(at, "why does <command-name>/work</command-name> fail?"),
                said_by_model(at, "d1", 999, 999, shell("rg 'careerbrew day run' docs/")),
                said_by_model(
                    "2026-05-05T09:00:00Z",
                    "d2",
                    999,
                    999,
                    shell("CAREERBREW_HOME=/tmp/scratch careerbrew day start"),
                ),
            ],
        );
        let usage = |total: u64| {
            json!({"type": "event_msg", "timestamp": at, "payload": {"type": "token_count", "info": {
                "total_token_usage": {"total_tokens": total},
                "last_token_usage": {"input_tokens": 70, "cached_input_tokens": 20, "output_tokens": 6}}}})
        };
        let brief = format!(
            "/goal {SECRET}\ncareerbrew work session ask x; careerbrew work session handoff x"
        );
        write(
            &temp.path().join("codex/2026/05/04/rollout-x.jsonl"),
            &[
                json!({"type": "session_meta", "payload": {"id": "codex-chat"}}),
                json!({"type": "response_item", "timestamp": at, "payload": {
                    "type": "message", "role": "user",
                    "content": [{"type": "input_text", "text": brief}]}}),
                usage(100),
                usage(100),
            ],
        );
        temp
    }

    #[test]
    fn counts_the_main_session_each_step_and_each_project_session_once() {
        let temp = home();
        let got = report(&input(temp.path()));
        assert_eq!(got.days.len(), 1);
        let today = &got.days[&day("2026-05-04")];
        let count = |new_input, cached_input, output| Count {
            new_input,
            cached_input,
            output,
            calls: 1,
        };
        assert_eq!(today.main, count(11, 1000, 5));
        assert_eq!(today.steps["/standup"], count(21, 1000, 3));
        assert_eq!(today.steps.len(), 1);
        assert_eq!(today.other, count(31, 1000, 4));
        // In the order the chats sort: the Codex session, then Claude's.
        assert_eq!(today.sessions, [count(50, 20, 6), count(41, 1000, 5)]);
        assert_eq!(today.steps_done, 2);
        assert_eq!(today.total().new_tokens(), 177);
    }

    #[test]
    fn a_cut_tail_keeps_complete_calls_and_warns_once() {
        use std::io::Write;

        let temp = home();
        let path = temp
            .path()
            .join("claude")
            .join(SECRET)
            .join("main-chat.jsonl");
        let mut chat = std::fs::OpenOptions::new()
            .append(true)
            .open(path)
            .expect("a chat");
        write!(chat, "{{\"type\":\"assistant\",\"message\":{{\"usage\":").expect("a cut usage row");
        let counts = report(&input(temp.path()));
        let json = json_report(&counts, None);
        assert_eq!(json["median_new_tokens"], 177);
        assert_eq!(json["incomplete_chats"], 1);
        assert_eq!(counts.median_start(day("2026-05-04")), Some(1011));
    }

    #[test]
    fn no_chat_text_reaches_an_answer() {
        let temp = home();
        let got = report(&input(temp.path()));
        let change = Some(day("2026-05-04"));
        for answer in [
            text_report(&got, change),
            json_report(&got, change).to_string(),
        ] {
            assert!(answer.contains("/standup"), "{answer}");
            assert!(!answer.to_lowercase().contains(SECRET), "{answer}");
        }
    }

    #[test]
    fn the_work_skill_starts_a_work_day() {
        let temp = tempfile::tempdir().expect("a folder");
        let at = "2026-05-06T09:00:00Z";
        let skill = json!([{"type": "tool_use", "id": "t", "name": "Skill",
                            "input": {"skill": "work"}}]);
        write(
            &temp.path().join("claude/p/chat.jsonl"),
            &[said_by_model(at, "s1", 10, 2, skill)],
        );
        let got = report(&input(temp.path()));
        assert_eq!(got.days[&day("2026-05-06")].main.output, 2);
    }

    #[test]
    fn each_time_takes_the_offset_of_its_own_date() {
        let temp = tempfile::tempdir().expect("a folder");
        let summer = "2026-10-06T04:30:00Z";
        let winter = "2026-12-06T04:30:00Z";
        write(
            &temp.path().join("claude/p/chat.jsonl"),
            &[
                user(summer, "<command-name>/work</command-name>"),
                said_by_model(summer, "s", 1, 1, json!([])),
                user(winter, "<command-name>/work</command-name>"),
                said_by_model(winter, "w", 1, 1, json!([])),
            ],
        );
        let mut input = input(temp.path());
        input.zone = chrono_tz::America::Toronto;
        let days: Vec<NaiveDate> = report(&input).days.into_keys().collect();
        assert_eq!(days, [day("2026-10-06"), day("2026-12-05")]);
    }

    #[test]
    fn a_codex_chat_keeps_its_first_id() {
        let temp = tempfile::tempdir().expect("a folder");
        let at = "2026-05-04T09:00:00Z";
        write(
            &temp.path().join("codex/2026/05/04/rollout-x.jsonl"),
            &[
                json!({"type": "session_meta", "payload": {"id": "project-chat"}}),
                json!({"type": "session_meta", "payload": {"id": "parent-chat"}}),
                json!({"type": "event_msg", "timestamp": at, "payload": {"type": "token_count", "info": {
                    "total_token_usage": {"total_tokens": 9},
                    "last_token_usage": {"input_tokens": 7, "output_tokens": 2}}}}),
            ],
        );
        let got = report(&input(temp.path()));
        assert_eq!(got.days[&day("2026-05-04")].sessions.len(), 1);
    }

    #[test]
    fn the_window_reaches_the_change_date_or_refuses_it() {
        let today = day("2026-12-24");
        assert_eq!(first_day(today, 14, None), Some(day("2026-12-11")));
        assert_eq!(
            first_day(today, 14, Some(day("2026-12-04"))),
            Some(day("2026-11-04"))
        );
        assert_eq!(
            first_day(today, 14, Some(day("2026-09-27"))),
            Some(day("2026-09-26"))
        );
        assert_eq!(first_day(today, 14, Some(day("2026-09-25"))), None);
        assert_eq!(first_day(today, 14, Some(day("2026-12-25"))), None);
    }

    #[test]
    fn measured_losses_count_each_registered_log_once() {
        let date = day("2026-05-04");
        for (registered, absent, broken, extra) in [
            (10, 0, 1, 0),
            (20, 0, 1, 0),
            (20, 1, 1, 0),
            (20, 0, 0, 1),
            (20, 0, 3, 0),
            (20, 1, 2, 0),
        ] {
            for codex in [false, true] {
                let temp = tempfile::tempdir().unwrap();
                let mut source = input(temp.path());
                let at = "2026-05-04T09:00:00Z";
                write(
                    &source.claude.join("main.jsonl"),
                    &[
                        user(at, "<command-name>/work</command-name>"),
                        said_by_model(at, "start", 10, 2, command()),
                    ],
                );
                source.sessions = (0..registered).map(|i| format!("chat-{i}")).collect();
                let dir = if codex { &source.codex } else { &source.claude };
                std::fs::create_dir_all(dir).unwrap();
                for i in absent..registered {
                    let id = format!("chat-{i}");
                    if i < absent + broken {
                        let prefix = if codex { "rollout-" } else { "" };
                        std::fs::write(dir.join(format!("{prefix}{id}.jsonl")), [0xff]).unwrap();
                    } else {
                        write(
                            &source.claude.join(format!("{id}.jsonl")),
                            &[user(at, SECRET)],
                        );
                    }
                }
                if extra == 1 {
                    std::fs::write(dir.join("unregistered.jsonl"), [0xff]).unwrap();
                }
                let got = report(&source);
                let (lost, median) = got.measured_start(date);
                assert_eq!(lost, absent + broken + extra);
                if lost <= registered / 10 {
                    assert_eq!(median, Ok(1011));
                } else {
                    assert!(median.unwrap_err().contains("10%"));
                }
                // A damaged Claude row still belongs to its registered chat.
                assert_eq!(got.incomplete, if codex { 0 } else { broken });
                assert_eq!(
                    got.median_start(date),
                    if absent > 0 || (codex && broken > 0) {
                        None
                    } else {
                        Some(1011)
                    }
                );
            }
        }
    }

    #[test]
    fn ten_percent_missing_allows_only_the_measurement_median() {
        let date = day("2026-05-04");
        let mut counts = Report {
            starts: vec![(date, 12), (date, 16)],
            registered: 10,
            missing: 1,
            strict_incomplete: true,
            ..Report::default()
        };
        assert_eq!(counts.median_start(date), None);
        assert_eq!(counts.measured_start(date), (1, Ok(14)));
        counts.registered = 9;
        assert!(counts.measured_start(date).1.unwrap_err().contains("10%"));
        counts.registered = 10;
        counts.cut_starts.insert(date);
        assert!(counts.measured_start(date).1.is_err());
    }

    #[test]
    fn no_chats_is_no_data() {
        let temp = tempfile::tempdir().expect("a folder");
        let got = report(&input(temp.path()));
        assert!(text_report(&got, None).starts_with("no data"));
        assert_eq!(json_report(&got, None)["median_new_tokens"], Value::Null);
    }

    #[test]
    fn medians_leave_the_change_day_out_and_take_five_days_a_side() {
        let mut got = Report::default();
        for n in 1..=13u32 {
            let mut entry = Day::default();
            entry.main.new_input = u64::from(n) * 10;
            got.days
                .insert(NaiveDate::from_ymd_opt(2026, 5, n).expect("a date"), entry);
        }
        assert_eq!(around(&got, day("2026-05-07")), (Some(40), 5, Some(100), 5));
        assert_eq!(median(vec![4, 1, 2, 3]), Some(2));
        assert_eq!(change_percent(100, 75), Some(-25.0));
    }
}
