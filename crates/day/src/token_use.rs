//! Tokens a `/work` day used, counted from local agent chats (US-137).
//!
//! Read-only: it reads Claude Code and Codex chat files and sends nothing.
//! No chat text can reach a result. Every name in a [`Report`] is a date, a
//! step name from careerbrew's own day records, or a `&'static str` of this
//! file. Chat text only selects among them.

use chrono::{DateTime, FixedOffset, NaiveDate};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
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
    /// The owner's zone: a chat time is UTC.
    pub zone: FixedOffset,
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

/// Lookups made more than once on one day.
#[derive(Debug, PartialEq, Eq)]
pub struct Cause {
    pub what: &'static str,
    /// Two or more chats made it, or one chat made it again.
    pub across_chats: bool,
    pub lookups: u64,
    pub repeats: u64,
    /// The repeated results, at four characters a token.
    pub tokens: u64,
}

#[derive(Debug, Default)]
pub struct Report {
    pub days: BTreeMap<NaiveDate, Day>,
    /// Costliest first.
    pub causes: Vec<Cause>,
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

struct Lookup {
    day: NaiveDate,
    what: &'static str,
    key: [u8; 32],
    tokens: u64,
}

#[derive(Default)]
struct Chat {
    id: String,
    /// The chat that started this one, for a subagent.
    parent: String,
    calls: Vec<Call>,
    lookups: Vec<Lookup>,
    /// Days the chat ran `/work`.
    work_days: BTreeSet<NaiveDate>,
    /// Its first message carries the project-session contract.
    briefed: bool,
    /// The text that may name a step: the description and the first message.
    brief: String,
    first: Option<DateTime<FixedOffset>>,
}

/// Programs a command may be named by. Anything else is "other command".
const PROGRAMS: [(&str, &str); 6] = [
    ("careerbrew", "careerbrew command"),
    ("gh", "gh command"),
    ("git", "git command"),
    ("cargo", "cargo command"),
    ("uv", "uv command"),
    ("curl", "curl command"),
];

fn command_kind(command: &str) -> &'static str {
    // The first part that does more than change the folder, past any `A=b`.
    let program = command
        .split(['&', ';', '\n'])
        .map(str::trim)
        .find(|part| !part.is_empty() && !part.starts_with("cd "))
        .and_then(|part| part.split_whitespace().find(|word| !word.contains('=')))
        .unwrap_or("");
    PROGRAMS
        .iter()
        .find(|(name, _)| *name == program)
        .map_or("other command", |(_, what)| what)
}

/// The kind of a tool call that looks something up, and the part of its
/// input that names what it looked up. None for a write or an unknown tool.
fn lookup(tool: &str, input: &Value) -> Option<(&'static str, String)> {
    let text = |key: &str| input.get(key).and_then(Value::as_str).unwrap_or_default();
    Some(match tool {
        "Read" => ("file read", text("file_path").to_owned()),
        "Grep" | "Glob" => ("file search", input.to_string()),
        "WebFetch" | "WebSearch" => ("web lookup", input.to_string()),
        "Bash" => (command_kind(text("command")), text("command").to_owned()),
        "exec" | "exec_command" | "shell" => {
            let raw = ["cmd", "command", "input"]
                .iter()
                .find_map(|key| input.get(*key))
                .map_or_else(|| input.to_string(), Value::to_string);
            (command_kind(raw.trim_matches('"')), raw)
        }
        _ if tool.starts_with("mcp__") => ("connector lookup", format!("{tool} {input}")),
        _ => return None,
    })
}

fn digest(what: &str, key: &str) -> [u8; 32] {
    Sha256::digest(format!("{what}\n{key}")).into()
}

/// The characters of a tool result, as four to a token.
fn tokens_of(content: &Value) -> u64 {
    let chars = match content {
        Value::String(text) => text.chars().count(),
        Value::Array(parts) => parts
            .iter()
            .filter_map(|part| part.get("text").and_then(Value::as_str))
            .map(|text| text.chars().count())
            .sum(),
        _ => 0,
    };
    chars as u64 / 4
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

fn runs_work(tool: &str, input: &Value) -> bool {
    let text = |key: &str| input.get(key).and_then(Value::as_str).unwrap_or_default();
    match tool {
        "Skill" => matches!(text("skill"), "work" | "careerbrew-work-day"),
        "Bash" | "exec" | "exec_command" | "shell" => {
            let command = input.to_string();
            command.contains("careerbrew day run") || command.contains("careerbrew day start")
        }
        _ => false,
    }
}

fn contract(text: &str) -> bool {
    text.contains("careerbrew work session ask") && text.contains("careerbrew work session handoff")
}

struct Reader<'a> {
    input: &'a Input,
    chat: Chat,
    /// Claude repeats one message on several lines; keep its largest counts.
    seen: HashMap<String, usize>,
    open: HashMap<String, usize>,
    spoke: bool,
    /// Codex: the last running total, to skip a repeated token event.
    total: u64,
}

impl Reader<'_> {
    fn day(&mut self, line: &Value) -> Option<NaiveDate> {
        let at = DateTime::parse_from_rfc3339(line["timestamp"].as_str()?).ok()?;
        let at = at.with_timezone(&self.input.zone);
        self.chat.first = Some(self.chat.first.map_or(at, |first| first.min(at)));
        Some(at.date_naive())
    }

    fn message(&mut self, day: NaiveDate, text: &str) {
        if text.is_empty() {
            return;
        }
        // A Claude slash command, or a Codex message that is the command.
        let command = text.trim_start();
        if command.contains("<command-name>/work</command-name>")
            || command == "/work"
            || command.starts_with("/work ")
        {
            self.chat.work_days.insert(day);
        }
        if !self.spoke {
            self.spoke = true;
            self.chat.briefed = contract(text);
            self.chat.brief.push_str(text);
        }
    }

    fn tool(&mut self, day: NaiveDate, id: &str, tool: &str, input: &Value) {
        if runs_work(tool, input) {
            self.chat.work_days.insert(day);
        }
        if let Some((what, key)) = lookup(tool, input) {
            self.open.insert(id.to_owned(), self.chat.lookups.len());
            self.chat.lookups.push(Lookup {
                day,
                what,
                key: digest(what, &key),
                tokens: 0,
            });
        }
    }

    fn result(&mut self, id: &str, content: &Value) {
        if let Some(at) = self.open.remove(id) {
            self.chat.lookups[at].tokens = tokens_of(content);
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
                if let (Some(id), true) = (message["id"].as_str(), usage.is_object()) {
                    let n = |key: &str| usage[key].as_u64().unwrap_or(0);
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
                    if part["type"] == "tool_use" {
                        let (id, tool) = (part["id"].as_str(), part["name"].as_str());
                        if let (Some(id), Some(tool)) = (id, tool) {
                            self.tool(day, id, tool, &part["input"]);
                        }
                    }
                }
            }
            Some("user") => {
                for part in content.as_array().into_iter().flatten() {
                    if part["type"] == "tool_result" {
                        if let Some(id) = part["tool_use_id"].as_str() {
                            self.result(id, &part["content"]);
                        }
                    }
                }
                if line["isMeta"] != true {
                    self.message(day, &said(content));
                }
            }
            _ => {}
        }
    }

    fn codex(&mut self, line: &Value) {
        let payload = &line["payload"];
        if line["type"] == "session_meta" {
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
                    self.message(day, &text);
                }
            }
            Some("function_call" | "custom_tool_call") => {
                let (Some(id), Some(tool)) =
                    (payload["call_id"].as_str(), payload["name"].as_str())
                else {
                    return;
                };
                let input = payload["arguments"]
                    .as_str()
                    .and_then(|text| serde_json::from_str::<Value>(text).ok())
                    .unwrap_or_else(|| json!({"input": payload["input"]}));
                self.tool(day, id, tool, &input);
            }
            Some("function_call_output" | "custom_tool_call_output") => {
                if let Some(id) = payload["call_id"].as_str() {
                    self.result(id, &payload["output"]);
                }
            }
            _ => {}
        }
    }
}

/// A line is parsed only when it can hold a count, a message or a tool.
const MARKS: [&str; 6] = [
    "\"usage\"",
    "\"user\"",
    "\"session_meta\"",
    "\"token_count\"",
    "_call",
    "tool_result",
];

fn read_chat(input: &Input, path: &Path, codex: bool) -> Option<Chat> {
    let file = std::fs::File::open(path).ok()?;
    let mut reader = Reader {
        input,
        chat: Chat {
            id: path.file_stem()?.to_string_lossy().into_owned(),
            ..Chat::default()
        },
        seen: HashMap::new(),
        open: HashMap::new(),
        spoke: false,
        total: 0,
    };
    let mut lines = BufReader::new(file);
    let mut bytes = Vec::new();
    loop {
        bytes.clear();
        if lines.read_until(b'\n', &mut bytes).ok()? == 0 {
            break;
        }
        let text = String::from_utf8_lossy(&bytes);
        if !MARKS.iter().any(|mark| text.contains(mark)) {
            continue;
        }
        let Ok(line) = serde_json::from_str::<Value>(&text) else {
            continue;
        };
        if codex {
            reader.codex(&line);
        } else {
            reader.claude(&line);
        }
    }
    Some(reader.chat)
}

/// Every `.jsonl` file under `dir` written on or after `since`, sorted.
/// A link is not followed.
fn files(dir: &Path, since: SystemTime, depth: u8, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<_> = entries.flatten().collect();
    entries.sort_by_key(std::fs::DirEntry::file_name);
    for entry in entries {
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        let path = entry.path();
        if kind.is_dir() && depth > 0 {
            files(&path, since, depth - 1, out);
        } else if kind.is_file()
            && path.extension().is_some_and(|ext| ext == "jsonl")
            && entry
                .metadata()
                .and_then(|meta| meta.modified())
                .is_ok_and(|at| at >= since)
        {
            out.push(path);
        }
    }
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
    files(&input.claude, since, 5, &mut paths);
    for path in paths {
        let Some(mut chat) = read_chat(input, &path, false) else {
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
    files(&input.codex, since, 4, &mut paths);
    chats.extend(paths.iter().filter_map(|path| read_chat(input, path, true)));
    count(input, chats)
}

/// One day's equal lookups, each with its chat.
type Lookups<'a> = BTreeMap<(NaiveDate, [u8; 32]), Vec<(&'a str, &'a Lookup)>>;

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
    // A resumed or forked chat copies its history: count each call once.
    let mut counted: HashSet<&str> = HashSet::new();
    let mut numbers: HashMap<(NaiveDate, &str), usize> = HashMap::new();
    let mut lookups = Lookups::new();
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
        for found in chat.lookups.iter().filter(|l| work_days.contains(&l.day)) {
            lookups
                .entry((found.day, found.key))
                .or_default()
                .push((&chat.id, found));
        }
    }
    for (date, day) in &mut days {
        day.steps_done = input.days.get(date).map_or(0, |d| d.done);
    }

    let mut causes: BTreeMap<(&'static str, bool), Cause> = BTreeMap::new();
    for same in lookups.values().filter(|same| same.len() > 1) {
        let what = same[0].1.what;
        let across_chats = same.iter().any(|(chat, _)| *chat != same[0].0);
        let cause = causes.entry((what, across_chats)).or_insert(Cause {
            what,
            across_chats,
            lookups: 0,
            repeats: 0,
            tokens: 0,
        });
        cause.lookups += 1;
        cause.repeats += same.len() as u64 - 1;
        cause.tokens += same[1..].iter().map(|(_, l)| l.tokens).sum::<u64>();
    }
    let mut causes: Vec<Cause> = causes.into_values().collect();
    causes.sort_by(|a, b| (b.tokens, b.repeats, a.what).cmp(&(a.tokens, a.repeats, b.what)));
    Report { days, causes }
}

/// How many causes a report lists.
const CAUSES: usize = 8;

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
    let causes: Vec<Value> = report
        .causes
        .iter()
        .take(CAUSES)
        .map(|c| {
            json!({"what": c.what, "across_chats": c.across_chats, "lookups": c.lookups,
                   "repeats": c.repeats, "tokens_estimate": c.tokens})
        })
        .collect();
    let mut out = json!({"days": days, "median_new_tokens": median_new(report), "causes": causes});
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
    let Some(middle) = median_new(report) else {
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
    if report.causes.is_empty() {
        text.push_str("no lookup was repeated on one day\n");
    } else {
        text.push_str("costliest repeated lookups (tokens are an estimate):\n");
    }
    for c in report.causes.iter().take(CAUSES) {
        let place = if c.across_chats {
            "by several chats"
        } else {
            "again in one chat"
        };
        text.push_str(&format!(
            "  {} {place}: {} lookup(s), {} repeat(s), about {} tokens\n",
            c.what, c.lookups, c.repeats, c.tokens
        ));
    }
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

    fn command(id: &str) -> Value {
        json!([{"type": "tool_use", "id": id, "name": "Bash",
                "input": {"command": format!("gh pr checks {SECRET}")}}])
    }

    fn result(at: &str, id: &str) -> Value {
        json!({"type": "user", "timestamp": at, "message": {"role": "user", "content": [
            {"type": "tool_result", "tool_use_id": id, "content": SECRET.repeat(40)}]}})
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
            zone: FixedOffset::east_opt(0).expect("UTC"),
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
                said_by_model(at, "m1", 10, 2, command("t1")),
                // The same message again, with a larger output.
                said_by_model(at, "m1", 10, 5, json!([{"type": "text", "text": SECRET}])),
                result(at, "t1"),
            ],
        );
        let agents = project.join("main-chat/subagents");
        write(
            &agents.join("agent-a.jsonl"),
            &[
                user(at, &format!("run /standup for {SECRET}")),
                said_by_model(at, "a1", 20, 3, command("t2")),
                result(at, "t2"),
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
                said_by_model(at, "d1", 999, 999, json!([])),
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
        assert_eq!(command_kind("cd /a && GH=1 gh pr view"), "gh command");
        assert_eq!(today.steps_done, 2);
        assert_eq!(today.total().new_tokens(), 177);
        assert_eq!(
            got.causes,
            [Cause {
                what: "gh command",
                across_chats: true,
                lookups: 1,
                repeats: 1,
                tokens: SECRET.len() as u64 * 10,
            }]
        );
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
