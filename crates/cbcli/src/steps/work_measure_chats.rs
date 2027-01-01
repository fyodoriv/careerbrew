//! Read priced calls from the same local archive and cohort for both periods.

use chrono::{NaiveDate, Utc};
use serde_json::Value;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

pub type Reading<T> = Result<T, &'static str>;
pub const BAD: &str = "unreadable chat answer. Check AgentsView and retry";
pub const MISSING: &str = "chat program missing. Install AgentsView and retry";
pub const TIMEOUT: &str = "chat archive did not finish in time. Wait a few minutes and retry";
pub const NO_COST: &str = "no priced calls. Check the archive dates and retry";
pub const NO_DELIVERY: &str = "no complete delivery list. Refresh the S29 receipt and retry";
pub const ZERO_DELIVERIES: &str = "no deliveries in this period. Check again after a merge";
pub const NO_BASELINE: &str = "no saved chat group. Run --save-baseline with the frozen inputs";
const EMPTY: &str = "no shared chats with priced calls. Check both periods and retry";
// Above this percentage, missing prices make both period estimates unreliable.
const MAX_UNPRICED_PERCENT: u64 = 5;
const UNPRICED: &str = "more than 5% of tokens have no price. Refresh local pricing and retry";
const WEEK_UNPRICED: &str =
    "more than 5% of tokens in the last seven days have no price. Refresh local pricing and retry";
const IDLE: &str = "no saved chat was active in this period";
const INCOMPLETE: &str = "incomplete chat usage. Refresh the local archive and retry";

const CONTEXT_LIMIT: u64 = 150_000;
const SESSION_LIMIT: usize = 4_000;

#[derive(Clone, Copy)]
enum Group {
    Long,
    Short,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Role {
    Worker,
    Coordinator,
    Other,
    Conflict,
}

fn recorded_role(row: &Value) -> Option<Role> {
    let mut found = None;
    for value in [
        &row["role"],
        &row["label"],
        &row["agent_label"],
        &row["session_kind"],
    ]
    .into_iter()
    .chain(row["labels"].as_array().into_iter().flatten())
    {
        let role = match value.as_str().or_else(|| value["name"].as_str()) {
            Some("worker") => Role::Worker,
            Some("coordinator") => Role::Coordinator,
            Some("reviewer" | "other" | "owner") => Role::Other,
            _ => continue,
        };
        if found.is_some_and(|r| r != role) {
            return Some(Role::Conflict);
        }
        found = Some(role);
    }
    found
}

fn folder_role(row: &Value, paths: &[PathBuf]) -> Option<Role> {
    let cwd = Path::new(row["cwd"].as_str()?);
    if paths.is_empty() || cwd.as_os_str().is_empty() {
        return None;
    }
    if paths.iter().any(|path| path.parent() == Some(cwd)) {
        return Some(Role::Coordinator);
    }
    for workspace in cwd.ancestors() {
        let Some(repo) = workspace.parent() else {
            continue;
        };
        if workspace.file_name().is_some()
            && repo
                .parent()
                .is_some_and(|p| p.ends_with("orca/workspaces"))
            && paths
                .iter()
                .any(|path| path.file_name() == repo.file_name())
        {
            return Some(Role::Worker);
        }
    }
    Some(Role::Other)
}

fn stamp(value: &Value) -> Option<i64> {
    Some(careerbrew_vault::clock::aware_at(value.as_str()?)?.timestamp())
}

struct Listed {
    explicit: Option<Role>,
    folder: Option<Role>,
    count: u64,
    span: Option<(i64, i64)>,
}

#[derive(Default)]
struct Roles {
    // A board claim identifies a worker even when the archive has no role label.
    counts: std::collections::BTreeMap<String, u64>,
    listed: std::collections::BTreeMap<String, Listed>,
    known: u64,
    coordinator: u64,
    workers: Vec<(String, Listed)>,
    unknown: bool,
    no_checkouts: bool,
    links: std::collections::BTreeMap<String, Vec<(String, u64)>>,
}

impl Roles {
    fn price(&mut self, id: &str, session: &Value, cost: u64) -> Reading<()> {
        let listed = self.listed.remove(id).ok_or(BAD)?;
        let role = match (listed.explicit, recorded_role(session)) {
            (Some(Role::Conflict), _) | (_, Some(Role::Conflict)) => None,
            (Some(a), Some(b)) if a != b => None,
            (a, b) => a.or(b).or(listed.folder),
        };
        if role.is_some() {
            self.known = self.known.checked_add(cost).ok_or(BAD)?;
        }
        match role {
            Some(Role::Coordinator) => {
                self.coordinator = self.coordinator.checked_add(cost).ok_or(BAD)?
            }
            Some(Role::Worker) => self.workers.push((id.to_owned(), listed)),
            None => self.unknown = true,
            _ => {}
        }
        Ok(())
    }
}

fn sessions(
    since: NaiveDate,
    through: NaiveDate,
    group: Group,
    paths: &[PathBuf],
    roles: &mut Roles,
    read: &impl Fn(&[&str]) -> Reading<Value>,
) -> Reading<BTreeSet<String>> {
    let first = since.to_string();
    let last = through.to_string();

    let (filter, count) = match group {
        Group::Long => ("--min-messages", "150"),
        Group::Short => ("--max-messages", "149"),
    };
    let flags = [
        "session",
        "list",
        "--local",
        "--json",
        "--date-from",
        &first,
        "--date-to",
        &last,
        "--include-automated",
        "--include-one-shot",
        filter,
        count,
        "--limit",
        "100",
    ];
    let mut ids = BTreeSet::new();
    let mut cursors = BTreeSet::new();
    let mut cursor: Option<String> = None;
    loop {
        let mut args = flags.to_vec();
        if let Some(cursor) = cursor.as_deref() {
            args.extend(["--cursor", cursor]);
        }
        let page = read(&args)?;
        for row in page["sessions"].as_array().ok_or(BAD)? {
            let id = row["id"]
                .as_str()
                .filter(|id| !id.is_empty() && !id.starts_with('-'))
                .ok_or(BAD)?;
            let messages = row["message_count"].as_u64().ok_or(BAD)?;
            roles.counts.insert(id.to_owned(), messages);
            roles.listed.insert(
                id.to_owned(),
                Listed {
                    explicit: recorded_role(row),
                    folder: folder_role(row, paths),
                    count: messages,
                    span: stamp(&row["started_at"]).zip(stamp(&row["ended_at"])),
                },
            );
            if let Some(links) = row["pr_links"].as_array() {
                for link in links {
                    if link["host"] != "github.com" {
                        continue;
                    }
                    let Some(repository) = link["repository"].as_str().filter(|s| !s.is_empty())
                    else {
                        continue;
                    };
                    let Some(number) = link["number"].as_u64().filter(|n| *n > 0) else {
                        continue;
                    };
                    roles
                        .links
                        .entry(id.to_owned())
                        .or_default()
                        .push((repository.to_owned(), number));
                }
            }
            if (messages >= 150) != matches!(group, Group::Long) || !ids.insert(id.to_owned()) {
                return Err(BAD);
            }
        }
        if ids.len() > SESSION_LIMIT {
            return Err(BAD);
        }
        match page.get("next_cursor") {
            None | Some(Value::Null) => break,
            Some(value) => {
                let next = value.as_str().ok_or(BAD)?;
                if next.is_empty() {
                    break;
                }
                if !cursors.insert(next.to_owned()) {
                    return Err(BAD);
                }
                cursor = Some(next.to_owned());
            }
        }
    }
    Ok(ids)
}

#[derive(Default, Clone, Copy, Debug, PartialEq)]
struct Coverage {
    tokens: u64,
    missing: u64,
    chats: usize,
}

impl Coverage {
    fn add(&mut self, other: Self) -> Reading<()> {
        self.tokens = self.tokens.checked_add(other.tokens).ok_or(BAD)?;
        self.missing = self.missing.checked_add(other.missing).ok_or(BAD)?;
        self.chats += other.chats;
        Ok(())
    }

    fn check(self) -> Reading<()> {
        if u128::from(self.missing) * 100
            > u128::from(self.tokens) * u128::from(MAX_UNPRICED_PERCENT)
        {
            return Err(UNPRICED);
        }
        Ok(())
    }
}

fn complete_rows(session: &Value) -> Reading<&[Value]> {
    if session["exit_code"] != 0 {
        return Err(INCOMPLETE);
    }
    let usage = &session["usage"];
    if usage["refresh_incomplete"] == true
        || usage["wait_incomplete"] == true
        || usage["capture_coverage"]["uncaptured_turns"]
            .as_u64()
            .unwrap_or(0)
            > 0
    {
        return Err(INCOMPLETE);
    }
    let rows = usage["breakdown"].as_array().ok_or(BAD)?;
    if usage["breakdown_count"].as_u64() != Some(rows.len() as u64) {
        return Err(INCOMPLETE);
    }
    Ok(rows)
}

pub(super) fn fixers_over(
    ids: &[&String],
    read: &impl Fn(&[&str]) -> Reading<Value>,
) -> Reading<usize> {
    let mut over = 0;
    usage(ids, read, |_, session| {
        if session["exit_code"] == 2 {
            return Err("Repair chat not found in the local archive.");
        }
        let rows = complete_rows(session)?;
        if rows.is_empty() {
            return Err(INCOMPLETE);
        }
        let mut total = 0u64;
        for row in rows {
            for key in [
                "input_tokens",
                "cache_creation_input_tokens",
                "output_tokens",
            ] {
                total = total
                    .checked_add(row[key].as_u64().ok_or(INCOMPLETE)?)
                    .ok_or(BAD)?;
            }
        }
        over += usize::from(total > 100_000);
        Ok(())
    })?;
    Ok(over)
}

fn priced(session: &Value, (since, through): Window) -> Reading<(u64, u64, Coverage)> {
    // AgentsView distinguishes a valid session with no figures from a failed lookup.
    if session["exit_code"] == 3 {
        return Ok((0, 0, Coverage::default()));
    }
    let usage = &session["usage"];
    let rows = complete_rows(session)?;
    let (mut long, mut total) = (0u64, 0u64);
    let mut coverage = Coverage::default();
    for row in rows {
        let stamp =
            careerbrew_vault::clock::aware_at(row["timestamp"].as_str().ok_or(BAD)?).ok_or(BAD)?;
        if !(since..=through).contains(&stamp.with_timezone(&Utc).date_naive()) {
            continue;
        }
        row["message_ordinal"].as_u64().ok_or(BAD)?;
        let context = row["input_tokens"]
            .as_u64()
            .ok_or(BAD)?
            .checked_add(row["cache_creation_input_tokens"].as_u64().ok_or(BAD)?)
            .ok_or(BAD)?
            .checked_add(row["cache_read_input_tokens"].as_u64().ok_or(BAD)?)
            .ok_or(BAD)?;
        let output = match row.get("output_tokens") {
            Some(n) => n.as_u64().ok_or(BAD)?,
            None => 0,
        };
        let tokens = context.checked_add(output).ok_or(BAD)?;
        coverage.tokens = coverage.tokens.checked_add(tokens).ok_or(BAD)?;
        let Some(cost) = row["cost"]["microdollars"].as_u64().filter(|_| {
            usage["cost_source"] != "reported"
                && row["has_cost"] == true
                && row["recorded_cost_priced"] != true
        }) else {
            coverage.chats = 1;
            coverage.missing = coverage.missing.checked_add(tokens).ok_or(BAD)?;
            continue;
        };
        total = total.checked_add(cost).ok_or(BAD)?;
        if context > CONTEXT_LIMIT {
            long = long.checked_add(cost).ok_or(BAD)?;
        }
    }
    Ok((long, total, coverage))
}

pub type Window = (NaiveDate, NaiveDate);

pub(super) fn window_reason((first, last): Window, reason: &'static str) -> &'static str {
    if (last - first).num_days() != 6 {
        return reason;
    }
    match reason {
        ZERO_DELIVERIES => "no deliveries in the last seven days. Check again after a merge",
        IDLE => "no saved chat was active in the last seven days",
        UNPRICED => WEEK_UNPRICED,
        _ => reason,
    }
}

// Keep only fingerprints in the encrypted baseline. Never emit them in a report.
fn fingerprint(id: &str) -> [u8; 32] {
    use sha2::{Digest, Sha256};
    Sha256::digest(id.as_bytes()).into()
}

struct Chat {
    cost: Reading<(u64, u64)>,
    recent: Reading<bool>,
}

/// One command invocation. Drop worker and PR identifiers after reading activity.
/// Only numeric readings and baseline cohort fingerprints can leave the command.
pub struct Archive {
    chats: Vec<([u8; 32], Chat)>,
    comparison: Reading<()>,
    short_cost: Reading<u64>,
    roles: Roles,
    coverage: Coverage,
}

pub struct CurrentShare {
    pub not_listed: usize,
    pub percent: Reading<f64>,
}

fn usage(
    ids: &[&String],
    read: &impl Fn(&[&str]) -> Reading<Value>,
    mut visit: impl FnMut(&str, &Value) -> Reading<()>,
) -> Reading<()> {
    for chunk in ids.chunks(16) {
        let mut args = vec![
            "session",
            "usage-batch",
            "--local",
            "--no-sync",
            "--json",
            "--",
        ];
        args.extend(chunk.iter().map(|id| id.as_str()));
        let answer = read(&args)?;
        let results = answer["results"]
            .as_array()
            .filter(|rows| rows.len() == chunk.len())
            .ok_or(BAD)?;
        for (id, session) in chunk.iter().zip(results) {
            if session["requested_id"] != id.as_str() {
                return Err(BAD);
            }
            visit(id, session)?;
        }
    }
    Ok(())
}

fn short_cost(
    window: Window,
    long: &BTreeSet<String>,
    paths: &[PathBuf],
    roles: &mut Roles,
    read: &impl Fn(&[&str]) -> Reading<Value>,
) -> Reading<(u64, Coverage)> {
    let ids = sessions(window.0, window.1, Group::Short, paths, roles, read)?;
    if !ids.is_disjoint(long) {
        return Err(BAD);
    }
    let mut total = 0u64;
    let mut coverage = Coverage::default();
    usage(&ids.iter().collect::<Vec<_>>(), read, |id, session| {
        let (_, cost, counts) = priced(session, window)?;
        roles.price(id, session, cost)?;
        coverage.add(counts)?;
        total = total.checked_add(cost).ok_or(BAD)?;
        Ok(())
    })?;
    Ok((total, coverage))
}

fn message_times(
    id: &str,
    count: u64,
    (first, last): Window,
    assistant_only: bool,
    read: &impl Fn(&[&str]) -> Reading<Value>,
) -> Reading<BTreeSet<i64>> {
    let mut times = BTreeSet::new();
    let in_window = |time: i64| {
        chrono::DateTime::from_timestamp(time, 0)
            .is_some_and(|at| (first..=last).contains(&at.date_naive()))
    };
    // Ordinals are cursors, not row counts. Some providers omit intermediate numbers.
    let mut next = 0u64;
    let mut seen = 0;
    loop {
        let page = read(&[
            "session",
            "messages",
            id,
            "--local",
            "--json",
            "--from",
            &next.to_string(),
            "--limit",
            "500",
        ])?;
        let messages = page["messages"].as_array().ok_or(INCOMPLETE)?;
        if messages.is_empty() {
            break;
        }
        for row in messages {
            let ordinal = row["ordinal"]
                .as_u64()
                .filter(|n| *n >= next)
                .ok_or(INCOMPLETE)?;
            next = ordinal.checked_add(1).ok_or(INCOMPLETE)?;
            seen += 1;
            if assistant_only && row["role"] != "assistant" {
                continue;
            }
            let time = stamp(&row["timestamp"]).ok_or(BAD)?;
            if in_window(time) {
                times.insert(time);
            }
        }
        if seen >= count && messages.len() < 500 {
            break;
        }
    }
    if seen < count {
        return Err(INCOMPLETE);
    }
    Ok(times)
}

fn commit_times(id: &str, read: &impl Fn(&[&str]) -> Reading<Value>) -> Reading<Vec<i64>> {
    let mut times = Vec::new();
    let activity = read(&["session", "commits", id, "--local", "--json"])?;
    for commit in activity["commits"].as_array().ok_or(INCOMPLETE)? {
        if commit["missing"] == true || commit["ambiguous"] == true {
            return Err(INCOMPLETE);
        }
        let time = stamp(&commit["committed_at"]).ok_or(BAD)?;
        times.push(time);
    }
    Ok(times)
}

fn worker_gaps(
    id: &str,
    count: u64,
    updates: &[i64],
    window: Window,
    read: &impl Fn(&[&str]) -> Reading<Value>,
) -> Reading<Vec<i64>> {
    let mut times = message_times(id, count, window, false, read)?;
    let (Some(&start), Some(&end)) = (times.first(), times.last()) else {
        return Ok(Vec::new());
    };
    // A later merge cannot resume a chat. Only events inside its messages split pauses.
    let span = start..=end;
    times.extend(
        updates
            .iter()
            .copied()
            .chain(commit_times(id, read)?)
            .filter(|at| span.contains(at)),
    );
    Ok(times
        .iter()
        .zip(times.iter().skip(1))
        .map(|(a, b)| b - a)
        .filter(|gap| *gap >= 90 * 60)
        .collect())
}

fn median_minutes(seconds: &mut [i64]) -> f64 {
    if seconds.is_empty() {
        return 0.0;
    }
    seconds.sort_unstable();
    let n = seconds.len();
    (seconds[(n - 1) / 2] + seconds[n / 2]) as f64 / 120.0
}

struct Stop<'a> {
    chat: &'a str,
    claimed: i64,
    board_time: i64,
    confirmed: i64,
    end: i64,
}

fn confirmed_stops(
    board: &careerbrew_workday::task_board::Board,
    window: Window,
) -> Reading<Vec<Stop<'_>>> {
    use careerbrew_workday::task_board::Kind;
    use std::collections::HashMap;
    if board.records().is_empty() {
        return Err("no board history");
    }
    let midnight = |day: NaiveDate| day.and_time(chrono::NaiveTime::MIN).and_utc().timestamp();
    let first = midnight(window.0);
    let end = midnight(window.1.succ_opt().ok_or("invalid window")?);
    if first >= end {
        return Err("no complete days in this window");
    }
    // Stored rows follow the installed writer's rules. A commit cannot change them.
    // Noon UTC on 2026-12-31 is about two hours after we verified the installation.
    const PROVEN_REFRESH_FROM: i64 = 1_798_718_400;
    let mut held = HashMap::<&str, (&str, i64, bool)>::new();
    let mut latest = HashMap::<&str, i64>::new();
    let mut waiting = HashMap::<&str, usize>::new();
    let mut stops = Vec::<Stop>::new();
    for row in board.records() {
        let at = careerbrew_vault::clock::aware_at(&row.at)
            .ok_or("damaged board time")?
            .timestamp();
        if !(first..end).contains(&at) {
            continue;
        }
        let task = row.task.as_str();
        let chat = row.chat.as_str();
        if matches!(row.kind, Kind::Claim | Kind::Finished) {
            if let Some(index) = waiting.remove(task) {
                stops[index].end = at;
            }
        }
        if matches!(row.kind, Kind::Claim | Kind::Finished | Kind::Handover) {
            if let Some((holder, claimed, had_process)) = held.remove(task) {
                // Board::take requires a proven exit to replace another holder directly.
                // A refresh with a new process can also happen while the old one lives.
                let returned = super::work_repair::watcher_row(row);
                let cleared = had_process && row.process.is_none() && at >= PROVEN_REFRESH_FROM;
                if returned || (row.kind == Kind::Claim && (chat != holder || cleared)) {
                    if returned {
                        waiting.insert(task, stops.len());
                    }
                    stops.push(Stop {
                        chat: holder,
                        claimed,
                        board_time: latest[holder],
                        confirmed: at,
                        end: if returned { end } else { at },
                    });
                }
            }
            if row.kind == Kind::Claim {
                held.insert(task, (chat, at, row.process.is_some()));
            }
        }
        latest.insert(chat, at);
    }
    Ok(stops)
}

fn worker_activity(
    chat: &str,
    window: Window,
    archive: Reading<&Archive>,
    read: &impl Fn(&[&str]) -> Reading<Value>,
) -> Reading<BTreeSet<i64>> {
    let counts = &archive?.roles.counts;
    let count = *counts
        .get(chat)
        .or_else(|| counts.get(&format!("codex:{chat}")))
        .ok_or(INCOMPLETE)?;
    let mut events = if count == 0 {
        BTreeSet::new()
    } else {
        message_times(chat, count, window, true, read)?
    };
    events.extend(commit_times(chat, read)?);
    Ok(events)
}

fn delays(
    board: &careerbrew_workday::task_board::Board,
    window: Window,
    archive: Reading<&Archive>,
    read: &impl Fn(&[&str]) -> Reading<Value>,
) -> Reading<(f64, usize, usize)> {
    let mut times = std::collections::HashMap::new();
    let mut fallback = 0;
    let mut seconds = Vec::new();
    for stop in confirmed_stops(board, window)? {
        if stop.board_time < stop.claimed
            || stop.board_time > stop.confirmed
            || stop.confirmed > stop.end
        {
            return Err("damaged board time");
        }
        // An incomplete chat has no trustworthy activity. Only its stops use board time.
        let activity = times.entry(stop.chat).or_insert_with(|| {
            worker_activity(stop.chat, window, archive, read).unwrap_or_default()
        });
        let start = activity
            .range(stop.claimed..=stop.confirmed)
            .next_back()
            .copied()
            .unwrap_or_else(|| {
                fallback += 1;
                stop.board_time
            });
        seconds.push(stop.end - start);
    }
    Ok((median_minutes(&mut seconds), seconds.len(), fallback))
}

pub(super) fn measurement_board(
    legacy: bool,
    load: impl FnOnce() -> Result<careerbrew_workday::task_board::Board, String>,
) -> Result<careerbrew_workday::task_board::Board, String> {
    if legacy {
        return Err("CAREERBREW_WORK_LEGACY=1 skips the board".into());
    }
    load()
}

pub(super) fn report_stops(
    board: Result<careerbrew_workday::task_board::Board, String>,
    window: Window,
    archive: Reading<&Archive>,
    read: &impl Fn(&[&str]) -> Reading<Value>,
    report: &mut Value,
) {
    report["stops_scope"] = Value::from(
        "Only watcher returns, direct replacements and proven restarts count. Older unconfirmed stops are excluded.",
    );
    match board.and_then(|b| delays(&b, window, archive, read).map_err(str::to_owned)) {
        Ok((minutes, total, fallback)) => {
            report["stuck_minutes"] = Value::from(minutes);
            report["stops"] = Value::from(total);
            report["board_time_stops"] = Value::from(fallback);
        }
        Err(reason) => {
            for key in ["stuck_minutes", "stops", "board_time_stops"] {
                report[key] = Value::from("no data");
                report[format!("{key}_reason")] = Value::from(reason.as_str());
            }
        }
    }
}

impl Archive {
    pub fn load(
        window: Window,
        recent: Option<Window>,
        all: bool,
        read: impl Fn(&[&str]) -> Reading<Value>,
    ) -> Reading<Self> {
        Self::load_for(window, recent, all, &[], read)
    }

    pub(super) fn load_for(
        window: Window,
        recent: Option<Window>,
        all: bool,
        paths: &[PathBuf],
        read: impl Fn(&[&str]) -> Reading<Value>,
    ) -> Reading<Self> {
        let mut roles = Roles {
            no_checkouts: paths.is_empty(),
            ..Roles::default()
        };
        let ids = sessions(window.0, window.1, Group::Long, paths, &mut roles, &read)?;
        let later = match recent {
            Some(other) if other != window => sessions(
                other.0,
                other.1,
                Group::Long,
                &[],
                &mut Roles::default(),
                &read,
            ),
            _ => Ok(BTreeSet::new()),
        };
        let in_recent =
            |id: &str| recent == Some(window) || later.as_ref().is_ok_and(|list| list.contains(id));
        let mut chats = Vec::new();
        let mut coverage = Coverage::default();
        let mut recent_coverage = Coverage::default();
        let eligible: Vec<_> = ids
            .iter()
            .filter(|id| all || recent.is_none() || in_recent(id))
            .collect();
        usage(&eligible, &read, |id, session| {
            let cost = priced(session, window).and_then(|(long, total, counts)| {
                coverage.add(counts)?;
                roles.price(id, session, total)?;
                Ok((long, total))
            });
            let shared = match recent {
                Some(other) if other != window && in_recent(id) => {
                    priced(session, other).and_then(|(_, total, counts)| {
                        // Count every overlapping chat toward the weekly limit, even without priced calls.
                        recent_coverage.add(counts)?;
                        Ok(total > 0)
                    })
                }
                _ => Ok(recent == Some(window)),
            };
            chats.push((
                fingerprint(id),
                Chat {
                    cost,
                    recent: shared,
                },
            ));
            Ok(())
        })?;
        // Preserve the long-chat group if short-chat cost and coverage are unavailable.
        let short_cost = if all {
            short_cost(window, &ids, paths, &mut roles, &read).and_then(|(cost, counts)| {
                coverage.add(counts)?;
                Ok(cost)
            })
        } else {
            Err(NO_DELIVERY)
        };
        Ok(Self {
            chats,
            comparison: later.and_then(|_| recent_coverage.check().map_err(|_| WEEK_UNPRICED)),
            short_cost,
            roles,
            coverage,
        })
    }

    pub(super) fn report_coverage(&self, report: &mut Value) {
        let counts = self.coverage;
        if self.short_cost.is_ok()
            && self.chats.iter().all(|(_, chat)| chat.cost.is_ok())
            && counts.tokens > 0
        {
            report["unpriced_chats"] = counts.chats.into();
            report["unpriced_token_percent"] =
                (100.0 * counts.missing as f64 / counts.tokens as f64).into();
        }
    }

    pub fn cost_per_merge(&self, delivered: u64) -> Reading<f64> {
        if delivered == 0 {
            return Err(ZERO_DELIVERIES);
        }
        Ok(self.total()? as f64 / 1_000_000.0 / delivered as f64)
    }

    fn total(&self) -> Reading<u64> {
        let mut sum = self.short_cost?;
        self.coverage.check()?;
        for (_, chat) in &self.chats {
            sum = sum.checked_add(chat.cost?.1).ok_or(BAD)?;
        }
        if sum == 0 {
            return Err(NO_COST);
        }
        Ok(sum)
    }

    pub(super) fn coordinator(&self) -> Result<f64, String> {
        let total = self.total()?;
        let roles = &self.roles;
        if u128::from(roles.known) * 10 < u128::from(total) * 9 {
            return Err(format!(
                "known roles cover {:.1}% of cost, below 90%{}",
                100.0 * roles.known as f64 / total as f64,
                if roles.no_checkouts {
                    " (no measured checkout)"
                } else {
                    ""
                }
            ));
        }
        Ok(100.0 * roles.coordinator as f64 / total as f64)
    }

    pub(super) fn long_silence(
        &self,
        window: Window,
        repo: Option<&Path>,
        read: &(impl Fn(&[&str]) -> Reading<Value> + Sync),
    ) -> Reading<f64> {
        self.short_cost?;
        let updates = std::sync::OnceLock::new();
        let workers = &self.roles.workers;
        let visit = |index: usize| {
            let (id, chat) = &workers[index];
            if chat.count == 0
                || chat
                    .span
                    .is_some_and(|(start, end)| (0..90 * 60).contains(&(end - start)))
            {
                return Ok(Vec::new());
            }
            let mut times = Vec::new();
            if let Some(links) = self.roles.links.get(id) {
                let (origin, history) = updates
                    .get_or_init(|| {
                        repo.and_then(|path| super::work_measure_changes::pr_updates(path, window))
                    })
                    .as_ref()
                    .ok_or("local PR history unavailable")?;
                for (name, number) in links {
                    if name.eq_ignore_ascii_case(origin) {
                        times.extend(history.get(number).into_iter().flatten().copied());
                    }
                }
            }
            worker_gaps(id, chat.count, &times, window, read)
        };
        // One deadline and PR history per invocation. Give each reader one chat,
        // then let the first available reader take the next one.
        let width = workers.len().min(4);
        let next = std::sync::atomic::AtomicUsize::new(width);
        let take = || next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let mut gaps = std::thread::scope(|scope| -> Reading<Vec<i64>> {
            let mut jobs = Vec::new();
            for first in 0..width {
                let visit = &visit;
                jobs.push(scope.spawn(move || -> Reading<Vec<i64>> {
                    let mut result = visit(first)?;
                    loop {
                        let index = take();
                        if index >= workers.len() {
                            break;
                        }
                        result.extend(visit(index)?);
                    }
                    Ok(result)
                }));
            }
            let mut all = Vec::new();
            for job in jobs {
                all.extend(job.join().map_err(|_| BAD)??);
            }
            Ok(all)
        })?;
        if self.roles.no_checkouts && self.roles.unknown && gaps.is_empty() {
            return Err("no measured checkout for chat roles");
        }
        if !self.roles.listed.is_empty() || (gaps.is_empty() && self.roles.unknown) {
            return Err("worker activity or chat roles are incomplete");
        }
        Ok(median_minutes(&mut gaps))
    }

    pub fn freeze(&self) -> Reading<(f64, Value)> {
        self.comparison?;
        self.coverage.check()?;
        let mut cohort = BTreeSet::new();
        for (id, chat) in &self.chats {
            if chat.recent? && chat.cost?.1 > 0 {
                cohort.insert(*id);
            }
        }
        if cohort.is_empty() {
            return Err(EMPTY);
        }
        Ok((
            self.share(&cohort)?,
            serde_json::to_value(cohort).map_err(|_| BAD)?,
        ))
    }

    pub fn current(&self, cohort: &Value) -> Reading<CurrentShare> {
        let saved: BTreeSet<[u8; 32]> =
            serde_json::from_value(cohort.clone()).map_err(|_| NO_BASELINE)?;
        if saved.is_empty() {
            return Err(NO_BASELINE);
        }
        // The date filter omits idle chats. Only listed members can add cost.
        let listed = self
            .chats
            .iter()
            .filter(|(id, _)| saved.contains(id))
            .count();
        Ok(CurrentShare {
            not_listed: saved.len() - listed,
            percent: if listed == 0 {
                Err(IDLE)
            } else {
                self.share(&saved)
            },
        })
    }

    fn share(&self, cohort: &BTreeSet<[u8; 32]>) -> Reading<f64> {
        self.coverage.check()?;
        let (mut long, mut total) = (0u64, 0u64);
        for (id, chat) in &self.chats {
            if !cohort.contains(id) {
                continue;
            }
            let (part, all) = chat.cost?;
            long = long.checked_add(part).ok_or(BAD)?;
            total = total.checked_add(all).ok_or(BAD)?;
        }
        if total == 0 {
            return Err(NO_COST);
        }
        Ok(long as f64 / total as f64 * 100.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const FIRST: &str = "2026-01-05";
    const LAST: &str = "2026-01-06";

    fn quote(cost: u64, context: u64, ordinal: u64, timestamp: &str) -> Value {
        json!({"cost":{"microdollars":cost},"has_cost":true,
            "cache_creation_input_tokens":0,"cache_read_input_tokens":1000,
            "input_tokens":context - 1000,"message_ordinal":ordinal,"timestamp":timestamp})
    }

    fn batch() -> Value {
        json!({"results":[{"requested_id":"fixture","exit_code":0,"usage":{
            "has_cost":true, "cost_source":"computed", "breakdown_count":3,
            "breakdown":[
                quote(30, 150_000, 1, "2026-01-05T01:00:00Z"),
                quote(10, 150_001, 2, "2026-01-06T01:00:00Z"),
                quote(400, 200_000, 3, "2026-01-07T01:00:00Z")
            ]
        }}]})
    }

    #[test]
    fn repair_usage_excludes_cache_reads() {
        let id = String::from("fixture");
        for (output, expected) in [(1, 0), (2, 1)] {
            let reply = json!({"results":[{"requested_id":"fixture","exit_code":0,
                "usage":{"breakdown_count":1,"breakdown":[{"input_tokens":99998,
                "cache_creation_input_tokens":1,"output_tokens":output,
                "cache_read_input_tokens":200000}]}}]});
            assert_eq!(fixers_over(&[&id], &|_| Ok(reply.clone())), Ok(expected));
        }
        assert!(fixers_over(&[&id], &|_| Err(MISSING)).is_err());
    }

    #[test]
    fn recorded_folders_classify_cost_without_opening_workspaces() {
        let mut coordinator = listed("a", "/sample/apps");
        let worker = listed("b", "/sample/orca/workspaces/widget/task/sub");
        let other = listed("c", "/sample/apps2");
        let archive = fixture_archive(vec![coordinator.clone(), worker, other]).unwrap();
        assert_eq!(archive.coordinator(), Ok(100.0 / 3.0));
        assert_eq!(archive.roles.workers.len(), 1);
        assert_eq!(archive.roles.workers[0].0, "b");
        for path in [
            "/sample/orca/workspaces/widget2/task",
            "/sample/orca/workspaces/widget",
            "/sample/orca2/workspaces/widget/task",
        ] {
            let archive = fixture_archive(vec![listed("a", path)]).unwrap();
            assert!(archive.roles.workers.is_empty());
            assert_eq!(archive.coordinator(), Ok(0.0));
        }
        coordinator["labels"] = json!(["worker"]);
        let archive = fixture_archive(vec![coordinator.clone()]).unwrap();
        assert_eq!(archive.roles.workers.len(), 1);
        coordinator["role"] = json!("coordinator");
        assert!(fixture_archive(vec![coordinator])
            .unwrap()
            .coordinator()
            .is_err());
        assert!(fixture_archive(vec![listed("d", "")])
            .unwrap()
            .coordinator()
            .is_err());
    }

    use careerbrew_workday::task_board::{Board, Kind, Record};
    use Kind::{Claim, Fact, Finished, Handover};

    fn row(board: &mut Board, chat: &str, kind: Kind, number: u64, time: &str) {
        board
            .push(Record {
                id: board.next_id(),
                task: "issue:sample/one#42".into(),
                kind,
                number,
                chat: chat.into(),
                host: if chat == "@watcher" {
                    "watcher"
                } else {
                    "codex"
                }
                .into(),
                process: None,
                at: format!("{FIRST}T{time}:00Z"),
                text: if kind.message() { "note" } else { "" }.into(),
                answers: None,
            })
            .unwrap();
    }

    #[test]
    fn repair_usage_uses_first_provider_claim() {
        use careerbrew_workday::fixer::{Journal, Phase, Row};
        let day = FIRST.parse().unwrap();
        let mut board = Board::default();
        row(&mut board, "worker", Claim, 1, "08:00");
        row(&mut board, "@watcher", Handover, 1, "08:10");
        row(&mut board, "provider", Claim, 2, "09:01");
        row(&mut board, "provider", Handover, 2, "09:10");
        row(&mut board, "later", Claim, 3, "09:11");
        let rows = Journal::from([(
            "issue:sample/one#42".into(),
            Row {
                index: 1,
                day: FIRST.into(),
                reason: "The restart is unknown.".into(),
                since: chrono::DateTime::parse_from_rfc3339(&format!("{FIRST}T09:00:00Z"))
                    .unwrap()
                    .timestamp_millis(),
                phase: Phase::Started("orca-id".into()),
            },
        )]);
        for exit in [0, 2] {
            let mut report = json!({});
            super::super::work_fixer::report_usage(&board, &rows, day, day, &mut report, &|args| {
                assert_eq!(
                    args,
                    [
                        "session",
                        "usage-batch",
                        "--local",
                        "--no-sync",
                        "--json",
                        "--",
                        "provider"
                    ]
                );
                Ok(if exit == 2 {
                    json!({"results":[{"requested_id":"provider","exit_code":2,"error":"session not found"}]})
                } else {
                    json!({"results":[{"requested_id":"provider","exit_code":0,"usage":{"breakdown_count":1,
                    "breakdown":[{"input_tokens":99998,"cache_creation_input_tokens":1,"output_tokens":2,"cache_read_input_tokens":200000}]}}]})
                })
            });
            assert_eq!(report["fixers"], 1);
            assert_eq!(report["fixers_ok"], 1);
            if exit == 2 {
                assert!(report["fixers_over"].is_null());
                assert_eq!(
                    report["fixers_over_reason"],
                    "Repair chat not found in the local archive."
                );
            } else {
                assert_eq!(report["fixers_over"], 1);
            }
        }
    }

    fn sample(board: Result<Board, String>) -> Value {
        sample_listed(board, "a")
    }
    fn sample_listed(board: Result<Board, String>, id: &str) -> Value {
        let window = (FIRST.parse().unwrap(), "2026-01-11".parse().unwrap());
        let archive =
            fixture_archive(vec![listed(id, "/sample/orca/workspaces/widget/task")]).unwrap();
        let read = |args: &[&str]| {
            Ok(match args[1] {
                "messages" => {
                    json!({"messages":[{"timestamp":"2026-01-05T09:00:00Z","ordinal":0},{"timestamp":"2026-01-05T09:02:00Z","ordinal":1}]})
                }
                "commits" => json!({"commits":[{"committed_at":"2026-01-05T09:03:00Z"}]}),
                _ => panic!("unexpected read"),
            })
        };
        let mut report =
            json!({"long_silence_minutes":archive.long_silence(window,None,&read).unwrap()});
        report_stops(board, window, Ok(&archive), &read, &mut report);
        report
    }

    #[test]
    fn three_hours_between_messages_only_changes_the_silence_reading() {
        let day = FIRST.parse().unwrap();
        let window = (day, day);
        let mut worker = listed("a", "/sample/orca/workspaces/widget/task");
        worker["ended_at"] = json!("2026-01-05T12:00:00Z");
        let archive = fixture_archive(vec![worker]).unwrap();
        let read = |args: &[&str]| {
            Ok(match args[1] {
                "messages" => {
                    json!({"messages":[{"timestamp":"2026-01-05T09:00:00Z","ordinal":0},{"timestamp":"2026-01-05T12:00:00Z","ordinal":1}]})
                }
                "commits" => json!({"commits":[]}),
                _ => panic!("unexpected read"),
            })
        };
        let mut b = Board::default();
        row(&mut b, "a", Claim, 1, "09:00");
        let mut report = json!({});
        report_stops(Ok(b), window, Ok(&archive), &read, &mut report);
        assert_eq!(archive.long_silence(window, None, &read), Ok(180.0));
        assert_eq!(report["stops"], 0);
        assert_eq!(report["stuck_minutes"], 0.0);
    }

    #[test]
    fn codex_list_prefix_preserves_commit_time() {
        let mut b = Board::default();
        row(&mut b, "a", Claim, 1, "09:00");
        row(&mut b, "b", Claim, 2, "09:10");
        let r = sample_listed(Ok(b), "codex:a");
        assert_eq!(r["stuck_minutes"], 7.0);
        assert_eq!(r["board_time_stops"], 0);
    }

    #[test]
    fn seven_minutes_from_last_commit_to_replacement() {
        let mut b = Board::default();
        row(&mut b, "a", Claim, 1, "09:00");
        row(&mut b, "b", Claim, 2, "09:10");
        let r = sample(Ok(b));
        assert_eq!(r["stuck_minutes"], 7.0);
        assert_eq!(r["stops"], 1);
        assert_eq!(r["board_time_stops"], 0);
    }

    #[test]
    fn quiet_worker_and_planned_ends_are_not_stops() {
        for end in [None, Some(Handover), Some(Finished)] {
            let mut b = Board::default();
            row(&mut b, "a", Claim, 1, "09:00");
            if let Some(kind) = end {
                row(&mut b, "a", kind, 1, "12:03");
                row(&mut b, "b", Claim, 2, "12:04");
            }
            let r = sample(Ok(b));
            assert_eq!(r["stops"], 0);
            assert_eq!(r["stuck_minutes"], 0.0);
        }
    }

    #[test]
    fn still_waiting_at_midnight_uses_latest_board_time() {
        let mut b = Board::default();
        row(&mut b, "b", Claim, 1, "23:00");
        row(&mut b, "b", Fact, 1, "23:40");
        row(&mut b, "@watcher", Handover, 1, "23:50");
        let r = sample(Ok(b));
        assert_eq!(r["stops"], 1);
        assert_eq!(r["board_time_stops"], 1);
        assert_eq!(r["stuck_minutes"], 8660.0);
    }

    #[test]
    fn sample_week() {
        let mut b = Board::default();
        row(&mut b, "b", Claim, 1, "08:55");
        row(&mut b, "a", Claim, 2, "09:00");
        row(&mut b, "@watcher", Handover, 2, "09:09");
        row(&mut b, "a", Claim, 3, "09:10");
        row(&mut b, "c", Claim, 4, "09:22");
        row(&mut b, "d", Claim, 5, "10:02");
        let r = sample(Ok(b));
        assert_eq!(r["long_silence_minutes"], 0.0);
        assert_eq!(r["stops"], 4);
        assert_eq!(r["stuck_minutes"], 9.5);
    }

    #[test]
    fn missing_or_damaged_board_has_no_number() {
        let mut b = Board::default();
        row(&mut b, "b", Claim, 1, "25:00");
        for board in [
            Err("unreadable board".to_string()),
            Ok(Board::default()),
            Ok(b),
        ] {
            let r = sample(board);
            assert_eq!(r["stuck_minutes"], "no data");
            assert!(r["stuck_minutes_reason"].is_string());
        }
    }

    #[test]
    fn two_exits_on_one_task_count_twice() {
        let mut b = Board::default();
        row(&mut b, "b", Claim, 1, "08:55");
        row(&mut b, "a", Claim, 2, "09:00");
        row(&mut b, "c", Claim, 3, "09:10");
        let r = sample(Ok(b));
        assert_eq!(r["stops"], 2);
        assert_eq!(r["stuck_minutes"], 6.0);
        assert_eq!(r["board_time_stops"], 1);
    }

    #[test]
    fn only_a_proven_process_loss_counts_as_a_restart() {
        for (date, hour, next, expected, minutes) in [
            ("2026-12-30", "09", None, 0, 0.0),
            ("2026-12-31", "09", None, 0, 0.0),
            ("2026-12-31", "12", Some(43), 0, 0.0),
            ("2026-12-31", "12", None, 1, 10.0),
        ] {
            let mut b = Board::default();
            for (minute, pid) in [("00", Some(42)), ("10", next)] {
                b.push(Record {
                    id: b.next_id(),
                    kind: Claim,
                    number: 1,
                    task: "issue:sample/one#42".into(),
                    host: "codex".into(),
                    chat: "b".into(),
                    at: format!("{date}T{hour}:{minute}:00Z"),
                    process: pid.map(|pid| careerbrew_workday::task_board::Process {
                        pid,
                        started_at: "start".into(),
                    }),
                    text: String::new(),
                    answers: None,
                })
                .unwrap();
            }
            let day = date.parse().unwrap();
            let mut r = json!({});
            report_stops(Ok(b), (day, day), Err(MISSING), &|_| panic!(), &mut r);
            assert_eq!(r["stops"], expected);
            assert_eq!(r["stuck_minutes"], minutes);
        }
    }

    #[test]
    fn incoming_message_does_not_shorten_the_stop() {
        let mut b = Board::default();
        row(&mut b, "a", Claim, 1, "08:55");
        row(&mut b, "b", Claim, 2, "09:10");
        let archive = fixture_archive(vec![listed("a", "")]).unwrap();
        let read = |args: &[&str]| {
            Ok(match args[1] {
                "messages" => json!({"messages":[
                    {"ordinal":0,"role":"assistant","timestamp":"2026-01-05T09:00:00Z"},
                    {"ordinal":1,"role":"user","timestamp":"2026-01-05T09:09:00Z"}
                ]}),
                "commits" => json!({"commits":[]}),
                _ => panic!(),
            })
        };
        let day = FIRST.parse().unwrap();
        assert_eq!(
            delays(&b, (day, day), Ok(&archive), &read),
            Ok((10.0, 1, 0))
        );
    }

    #[test]
    fn legacy_skips_board_without_losing_long_silence() {
        let day = FIRST.parse().unwrap();
        let archive =
            fixture_archive(vec![listed("a", "/sample/orca/workspaces/widget/task")]).unwrap();
        let mut r = json!({"long_silence_minutes":archive.long_silence((day,day),None,&|_|panic!()).unwrap()});
        let board = measurement_board(true, || panic!("opened board in legacy mode"));
        report_stops(board, (day, day), Ok(&archive), &|_| panic!(), &mut r);
        for key in ["stuck_minutes", "stops", "board_time_stops"] {
            assert_eq!(r[key], "no data");
            assert_eq!(
                r[format!("{key}_reason")],
                "CAREERBREW_WORK_LEGACY=1 skips the board"
            );
        }
        assert_eq!(r["long_silence_minutes"], 0.0);
    }

    #[test]
    fn unreadable_chat_only_changes_its_own_stop() {
        let mut b = Board::default();
        row(&mut b, "a", Claim, 1, "08:55");
        row(&mut b, "b", Claim, 2, "09:10");
        row(&mut b, "b", Fact, 2, "09:15");
        row(&mut b, "c", Claim, 3, "09:20");
        let day = FIRST.parse().unwrap();
        let archive = fixture_archive(vec![listed("a", ""), listed("b", "")]).unwrap();
        for broken in ["messages", "commits"] {
            let read = |args: &[&str]| {
                if args[2] == "b" && args[1] == broken {
                    return Err(INCOMPLETE);
                }
                Ok(match args[1] {
                    "messages" => json!({"messages":[
                        {"ordinal":0,"role":"assistant","timestamp":"2026-01-05T09:00:00Z"},
                        {"ordinal":1,"role":"assistant","timestamp":"2026-01-05T09:18:00Z"}
                    ]}),
                    "commits" => json!({"commits":[]}),
                    _ => panic!(),
                })
            };
            assert_eq!(delays(&b, (day, day), Ok(&archive), &read), Ok((7.5, 2, 1)));
        }
    }

    fn listed(id: &str, cwd: &str) -> Value {
        json!({"id":id,"message_count":2,"cwd":cwd,"labels":[],
            "started_at":"2026-01-05T00:00:00Z","ended_at":"2026-01-05T00:45:00Z",
            "pr_links":[],"entrypoint":"cli"})
    }

    fn fixture_archive(rows: Vec<Value>) -> Reading<Archive> {
        fixture_with_paths(rows, &["/sample/apps/widget".into()])
    }

    fn fixture_with_paths(rows: Vec<Value>, paths: &[PathBuf]) -> Reading<Archive> {
        let date = FIRST.parse().unwrap();
        Archive::load_for((date, date), None, true, paths, |args| {
            Ok(match args[1] {
                "list" => {
                    let long = args.contains(&"--min-messages");
                    let sessions: Vec<_> = rows
                        .iter()
                        .filter(|row| (row["message_count"].as_u64().unwrap() >= 150) == long)
                        .collect();
                    json!({"sessions":sessions})
                }
                "usage-batch" => json!({"results":args[6..].iter().map(|id| {
                    json!({"requested_id":id,"exit_code":0,"usage":{"breakdown_count":1,
                        "breakdown":[quote(10,2000,0,"2026-01-05T00:00:00Z")]}})
                }).collect::<Vec<_>>()}),
                _ => return Err(BAD),
            })
        })
    }

    #[test]
    fn broken_links_do_not_break_usage_or_activity() {
        let mut row = listed("a", "/sample/orca/workspaces/widget/task");
        row["message_count"] = json!(150);
        row["pr_links"] = json!([
            {"host":"github.com","number":8,"url":"https://example.com/a"},
            {"host":"github.com","repository":"sample/widget","url":"https://example.com/b"}
        ]);
        let archive = fixture_archive(vec![row.clone()]).unwrap();
        assert_eq!(archive.cost_per_merge(1), Ok(0.00001));
        assert_eq!(
            archive.current(&json!([fingerprint("a")])).unwrap().percent,
            Ok(0.0)
        );
        let date = FIRST.parse().unwrap();
        assert_eq!(
            archive.long_silence((date, date), None, &|args| {
                assert_eq!(args[1], "commits");
                Ok(json!({"commits":[]}))
            }),
            Ok(0.0)
        );
        row["pr_links"]
            .as_array_mut()
            .unwrap()
            .push(json!({"host":"github.com","number":9,
            "repository":"sample/widget","url":"https://example.com/c"}));
        let archive = fixture_archive(vec![row]).unwrap();
        assert_eq!(
            archive.roles.links["a"],
            vec![("sample/widget".to_string(), 9)]
        );
    }

    #[test]
    fn sparse_messages_cross_a_full_page() {
        let date = FIRST.parse().unwrap();
        let mut worker = listed("b", "/sample/orca/workspaces/widget/task");
        worker["message_count"] = json!(687);
        worker["ended_at"] = json!("2026-01-05T02:00:00Z");
        let archive = fixture_archive(vec![worker]).unwrap();
        let result = archive.long_silence((date, date), None, &|args| {
            if args[1] == "commits" {
                return Ok(json!({"commits":[]}));
            }
            assert_eq!(args[8], "500");
            let page = match args[6] {
                "0" => 0..500,
                "645" => 500..687,
                _ => panic!("unexpected cursor"),
            };
            let rows: Vec<_> = page.map(|i| json!({
                "ordinal": if i < 250 { i } else { i + 145 },
                "timestamp": if i < 500 {"2026-01-05T00:00:00Z"} else {"2026-01-05T02:00:00Z"}
            })).collect();
            Ok(json!({"messages":rows}))
        });
        assert_eq!(result, Ok(120.0));
    }

    #[test]
    fn sparse_ordinals_advance_by_position_but_verify_row_count() {
        let date = FIRST.parse().unwrap();
        let mut worker = listed("b", "/sample/orca/workspaces/widget/task");
        worker["ended_at"] = Value::Null;
        let archive = fixture_archive(vec![worker]).unwrap();
        for (ordinals, expected) in [
            (vec![2, 831], Ok(120.0)),
            (vec![2], Err(INCOMPLETE)),
            (vec![2, 2], Err(INCOMPLETE)),
            (vec![2, 1], Err(INCOMPLETE)),
            (vec![2, 3, 4], Ok(120.0)),
        ] {
            let result = archive.long_silence((date, date), None, &|args| {
                if args[1] == "commits" {
                    return Ok(json!({"commits":[]}));
                }
                assert_eq!(args[8], "500");
                let offset = match args[6] {
                    "0" => 0,
                    "3" => 1,
                    _ => panic!("unexpected cursor"),
                };
                let end = if offset == 0 { 1 } else { ordinals.len() };
                let rows = (offset..end)
                    .map(|i| {
                        json!({"ordinal":ordinals[i],
                    "timestamp":if i==0 {"2026-01-05T00:00:00Z"} else {"2026-01-05T02:00:00Z"}})
                    })
                    .collect::<Vec<_>>();
                Ok(json!({"messages":rows}))
            });
            assert_eq!(result, expected);
        }
    }

    #[test]
    fn short_workers_skip_all_reads_even_with_a_later_commit() {
        let date = FIRST.parse().unwrap();
        let archive =
            fixture_archive(vec![listed("a", "/sample/orca/workspaces/widget/task")]).unwrap();
        assert_eq!(
            archive.long_silence((date, date), None, &|_| panic!("short chat read")),
            Ok(0.0)
        );
        assert_eq!(
            archive.long_silence((date, date), None, &|_| Ok(
                json!({"commits":[{"committed_at":"2026-01-05T03:00:00Z"}]})
            )),
            Ok(0.0)
        );
    }

    #[test]
    fn worker_that_grows_after_listing_includes_the_new_pause() {
        let date = FIRST.parse().unwrap();
        let mut row = listed("a", "/sample/orca/workspaces/widget/task");
        row["ended_at"] = Value::Null;
        let archive = fixture_archive(vec![row]).unwrap();
        let result = archive.long_silence((date, date), None, &|args| {
            if args[1] == "commits" {
                return Ok(json!({"commits":[]}));
            }
            Ok(json!({"messages":[
                {"ordinal":0,"timestamp":"2026-01-05T00:00:00Z"},
                {"ordinal":1,"timestamp":"2026-01-05T00:45:00Z"},
                {"ordinal":2,"timestamp":"2026-01-05T03:15:00Z"}
            ]}))
        });
        assert_eq!(result, Ok(150.0));
    }

    #[test]
    fn empty_worker_needs_no_activity() {
        let date = FIRST.parse().unwrap();
        let mut row = listed("a", "/sample/orca/workspaces/widget/task");
        row["message_count"] = json!(0);
        row["started_at"] = Value::Null;
        let archive = fixture_archive(vec![row]).unwrap();
        assert_eq!(
            archive.long_silence((date, date), None, &|_| Err(BAD)),
            Ok(0.0)
        );
    }

    #[test]
    fn worker_reads_use_a_bounded_group() {
        let date = FIRST.parse().unwrap();
        let rows = (0..8)
            .map(|i| {
                let mut row = listed(&i.to_string(), "/sample/orca/workspaces/widget/task");
                row["ended_at"] = Value::Null;
                row
            })
            .collect();
        let archive = fixture_archive(rows).unwrap();
        let threads = std::sync::Mutex::new(std::collections::HashSet::new());
        assert_eq!(
            archive.long_silence((date, date), None, &|args| {
                threads.lock().unwrap().insert(std::thread::current().id());
                if args[1] == "commits" {
                    return Ok(json!({"commits":[]}));
                }
                Ok(
                    json!({"messages":[{"ordinal":0,"timestamp":"2026-01-05T00:00:00Z"},
                {"ordinal":1,"timestamp":"2026-01-05T00:45:00Z"}]}),
                )
            }),
            Ok(0.0)
        );
        assert!((2..=4).contains(&threads.lock().unwrap().len()));
    }

    #[test]
    fn folder_roles_require_a_measured_checkout() {
        let date = FIRST.parse().unwrap();
        let mut row = listed("a", "/sample/apps");
        let archive = fixture_with_paths(vec![row.clone()], &[]).unwrap();
        assert!(archive.coordinator().unwrap_err().contains("checkout"));
        assert!(archive
            .long_silence((date, date), None, &|_| Err(BAD))
            .unwrap_err()
            .contains("checkout"));
        row["labels"] = json!(["coordinator"]);
        let archive = fixture_with_paths(vec![row], &[]).unwrap();
        assert_eq!(archive.coordinator(), Ok(100.0));
        assert_eq!(
            archive.long_silence((date, date), None, &|_| Err(BAD)),
            Ok(0.0)
        );
    }

    #[test]
    fn only_activity_between_messages_can_split_a_pause() {
        let date: NaiveDate = FIRST.parse().unwrap();
        let start = date.and_hms_opt(10, 0, 0).unwrap().and_utc().timestamp();
        for (end, updates, expected) in [
            ("10:30", vec![start + 330 * 60], vec![]),
            ("10:30", vec![start - 300 * 60], vec![]),
            ("12:30", vec![start + 75 * 60], vec![]),
            ("12:30", vec![], vec![150 * 60]),
        ] {
            let read = |args: &[&str]| {
                if args[1] == "commits" {
                    return Ok(json!({"commits":[{"committed_at":"2026-01-05T18:00:00Z"}]}));
                }
                Ok(
                    json!({"messages":[{"ordinal":0,"timestamp":"2026-01-05T10:00:00Z"},
                    {"ordinal":1,"timestamp":format!("2026-01-05T{end}:00Z")}]}),
                )
            };
            assert_eq!(
                worker_gaps("b", 2, &updates, (date, date), &read),
                Ok(expected)
            );
        }
    }

    #[test]
    fn labels_cover_cost_and_activity_breaks_worker_gaps() {
        let date = FIRST.parse().unwrap();
        for unknown in [10, 11] {
            let read = |args: &[&str]| {
                Ok(match args[1] {
                    "list" if args.contains(&"--min-messages") => json!({"sessions":[
                        {"id":"a","labels":["coordinator"],"message_count":150}
                    ]}),
                    "list" => json!({"sessions":[
                        {"id":"b","role":"worker","message_count":3},
                        {"id":"c","message_count":1}
                    ]}),
                    "usage-batch" => json!({"results":args[6..].iter().map(|id| {
                        let amount = match *id {"a"=>40,"b"=>50,_=>unknown};
                        json!({"requested_id":id,"exit_code":0,"usage":{"breakdown_count":1,
                            "breakdown":[quote(amount,2000,0,"2026-01-05T00:00:00Z")]}})
                    }).collect::<Vec<_>>()}),
                    "messages" => json!({"messages":[
                        {"ordinal":0,"timestamp":"2026-01-05T00:00:00Z"},
                        {"ordinal":1,"timestamp":"2026-01-05T02:00:00Z"},
                        {"ordinal":2,"timestamp":"2026-01-05T05:00:00Z"}
                    ]}),
                    "commits" => json!({"commits":[{"committed_at":"2026-01-05T01:00:00Z"}]}),
                    _ => return Err(BAD),
                })
            };
            let mut archive = Archive::load((date, date), None, true, read).unwrap();
            let update = date.and_hms_opt(3, 30, 0).unwrap().and_utc().timestamp();
            assert_eq!(
                worker_gaps("b", 3, &[update], (date, date), &read),
                Ok(vec![5400, 5400])
            );
            assert_eq!(
                worker_gaps("b", 3, &[update - 600, update + 600], (date, date), &read),
                Ok(vec![])
            );
            if unknown == 10 {
                assert_eq!(archive.coordinator(), Ok(40.0));
            } else {
                assert!(archive.coordinator().unwrap_err().contains("89.1%"));
            }
            assert_eq!(archive.long_silence((date, date), None, &read), Ok(180.0));
            assert!(archive
                .long_silence((date, date), None, &|_| Err(BAD))
                .is_err());
            let active = |args: &[&str]| {
                let mut value = read(args)?;
                if args[1] == "messages" {
                    value["messages"][2]["timestamp"] = json!("2026-01-05T03:00:00Z");
                }
                Ok(value)
            };
            assert!(archive.long_silence((date, date), None, &active).is_err());
            archive.roles.unknown = false;
            assert_eq!(archive.long_silence((date, date), None, &active), Ok(0.0));
        }
    }

    #[test]
    fn a_missing_session_or_partial_usage_cannot_produce_a_share() {
        let first = FIRST.parse().unwrap();
        let last = LAST.parse().unwrap();

        let mut data = batch();
        data["results"][0]["exit_code"] = json!(2);
        assert_eq!(priced(&data["results"][0], (first, last)), Err(INCOMPLETE));
        let mut data = batch();
        data["results"][0]["usage"]["breakdown_count"] = json!(4);
        assert_eq!(priced(&data["results"][0], (first, last)), Err(INCOMPLETE));
        let mut data = batch();
        data["results"][0]["usage"]["has_cost"] = json!(false);
        data["results"][0]["usage"]["cost_source"] = Value::Null;
        data["results"][0]["usage"]["breakdown"][2]["has_cost"] = json!(false);
        assert_eq!(
            priced(&data["results"][0], (first, last)),
            Ok((
                10,
                40,
                Coverage {
                    tokens: 300_001,
                    ..Coverage::default()
                }
            ))
        );
    }
}
