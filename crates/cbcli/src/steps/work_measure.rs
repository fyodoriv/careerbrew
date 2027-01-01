//! Local measurements for the /work change plan.
use super::work_measure_changes::Checkouts;
use super::{
    rust31, unowned, work_measure_changes, work_measure_chats, work_measure_surface, work_study,
    Ctx,
};
use crate::{args::Parsed, Outcome};
use careerbrew_tutor as data;
use chrono::{DateTime, Days, FixedOffset, NaiveDate, Utc};
use serde_json::{json, Map, Value};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

pub const COMMANDS: &[&str] = &["work.measure", "work.brief", "work.start"];
pub const STEP: super::Step = super::Step {
    id: "work-measure",
    commands: COMMANDS,
    run,
};

const BASELINE: &str = "work/measure/baseline.json";
const STARTS: &str = "work/measure/starts.jsonl";
const DAILY: &str = "work/measure/daily.json";
const MERGES: &str = "work/measure/merges.json";
const NO_DATA: &str = "no data";
const FIRST: &str = "2026-11-30";
const LAST: &str = "2026-12-27";

const FIELDS: &[&str] = &[
    "unpriced_chats",
    "unpriced_token_percent",
    "start_ok_percent",
    "long_chat_percent",
    "cost_per_merge",
    "start_tokens",
    "start_tokens_missing_chats",
    "coordinator_percent",
    "study_days",
    "goal_percent",
    "goal_percent_without_rebuild",
    "stuck_minutes",
    "surface",
    "owner_minutes_week",
    "bad_merge_percent",
    "main_red",
    "leak_findings",
    "tokens_per_merge",
    "board_text_percent",
    "runner_minutes_per_merge",
    "runner_minutes_over_start_percent",
    "lines_per_merge",
    "inside_percent",
    "waiting_changes",
    "days",
    "baseline_saved",
    "work_starts_ok",
    "repeat_right_percent",
    "handover_on_board",
    "repairs_ok",
    "coordinator_chats",
    "work_days_ok",
    "days_behind",
    "update_seconds",
    "stale_starts",
    "revert_tested",
    "items_lost",
    "extra_taps",
    "draft_sources",
    "facts_lost",
    "taught_twice",
    "score_files",
    "met",
    "decided",
];

fn day(value: &Value) -> Option<NaiveDate> {
    value.as_str()?.parse().ok()
}

fn percent(part: f64, all: f64) -> Option<f64> {
    (all > 0.0 && (0.0..=all).contains(&part)).then(|| part / all * 100.0)
}

fn measure_slots() -> Value {
    Value::Object(
        FIELDS
            .iter()
            .map(|key| ((*key).to_owned(), json!(NO_DATA)))
            .collect(),
    )
}

fn set(report: &mut Value, key: &str, value: Option<impl Into<Value>>) {
    if let Some(value) = value {
        report[key] = value.into();
    }
}

fn outcome(message: String, code: i32) -> Outcome {
    let (stdout, stderr) = if code == 0 {
        (message, String::new())
    } else {
        (String::new(), message)
    };
    Outcome {
        stdout,
        stderr,
        code,
        emit_event: true,
    }
}

fn counter(program: &Path, args: &[&str]) -> Option<Value> {
    counter_with_timeout(program, args, Duration::from_secs(120))
}

fn counter_with_timeout(
    program: &Path,
    args: &[&str],
    timeout: std::time::Duration,
) -> Option<Value> {
    let mut command = Command::new(program);
    command.args(args);
    let (status, stdout) = careerbrew_sources::transport::quiet_group(command, timeout)?;
    status
        .success()
        .then(|| serde_json::from_str(&stdout).ok())
        .flatten()
}

fn owner_weeks(tooling: &Path) -> Option<Value> {
    counter(&tooling.join("bin/owner-time"), &["weeks", "--json"])
}

fn owner_average(weeks: &Value, first: NaiveDate, end: NaiveDate) -> Option<f64> {
    let rows = weeks.as_array()?;
    let mut start = first;
    let mut total = 0.0;
    let mut count = 0;
    while start.checked_add_days(Days::new(6))? <= end {
        let row = rows.iter().find(|row| day(&row["start"]) == Some(start))?;
        total += row["owner_minutes"].as_f64().filter(|n| *n >= 0.0)?;
        count += 1;
        start = start.checked_add_days(Days::new(7))?;
    }
    (count > 0 && start.pred_opt()? == end).then(|| total / f64::from(count))
}

fn latest_tokens(weeks: &Value, since: Option<NaiveDate>, today: NaiveDate) -> Option<f64> {
    let latest = weeks.as_array()?.first()?;
    let from = day(&latest["from"])?;
    let through = day(&latest["through"])?;
    if since.is_some_and(|since| from < since)
        || from.checked_add_days(Days::new(6))? != through
        || through != today.pred_opt()?
    {
        return None;
    }
    Some(latest["tokensPerPR"].as_f64().filter(|n| *n >= 0.0)? / 1_000_000.0)
}

fn latest_owner(result: &Value, since: Option<NaiveDate>, today: NaiveDate) -> Option<f64> {
    let latest = result["weeks"].as_array()?.last()?;
    let start = day(&latest["start"])?;
    let end = start.checked_add_days(Days::new(6))?;
    if since.is_some_and(|since| start < since)
        || end >= today
        || (today - end).num_days() > 7
        || latest["complete"] != true
        || !matches!(
            latest["owner_minutes_source"].as_str(),
            Some("measured" | "estimate")
        )
    {
        return None;
    }
    latest["owner_minutes"]
        .as_f64()
        .filter(|minutes| *minutes >= 0.0)
}

fn tooling_numbers(
    tooling: Option<&Path>,
    since: Option<NaiveDate>,
    now: DateTime<FixedOffset>,
) -> (Option<f64>, Option<f64>) {
    let Some(tooling) = tooling else {
        return (None, None);
    };
    let today = now.with_timezone(&Utc).date_naive();
    let script = tooling.join("token-usage.mjs");
    std::thread::scope(|scope| {
        let tokens = scope.spawn(|| {
            script.to_str().and_then(|script| {
                counter(Path::new("node"), &[script, "--json"])
                    .and_then(|weeks| latest_tokens(&weeks, since, today))
            })
        });
        let owner = counter(
            &tooling.join("bin/upkeep-report"),
            &["--json", "--weeks", "1"],
        )
        .and_then(|report| latest_owner(&report, since, today));
        (tokens.join().unwrap_or_default(), owner)
    })
}

fn runner_receipt() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("REVAMP_LAST_SENT").filter(|path| !path.is_empty()) {
        return Some(path.into());
    }
    if let Some(path) = std::env::var_os("REVAMP_LAST_SYNC").filter(|path| !path.is_empty()) {
        return Some(PathBuf::from(path).with_file_name("metrics-last-sent.jsonl"));
    }
    let home = std::env::var_os("REVAMP_HOME")
        .filter(|path| !path.is_empty())
        .or_else(|| std::env::var_os("HOME"))?;
    Some(PathBuf::from(home).join(".local/state/revamp/metrics-last-sent.jsonl"))
}

fn runner_minutes(text: &str, since: Option<NaiveDate>, now: DateTime<FixedOffset>) -> Option<f64> {
    let mut latest = None;
    for line in text.lines().filter(|line| !line.trim().is_empty()) {
        let event: Value = serde_json::from_str(line).ok()?;
        let gauge = &event["properties"];
        if gauge["name"] != "ci_runner_min_per_merge_7d" {
            continue;
        }
        let stamp = careerbrew_vault::clock::aware_at(event["timestamp"].as_str()?)?;
        let reading = (gauge["readable"] == true)
            .then(|| gauge["value"].as_f64().filter(|minutes| *minutes >= 0.0))
            .flatten();
        if latest.is_none_or(|(previous, _)| stamp >= previous) {
            latest = Some((stamp, reading));
        }
    }
    let (stamp, reading) = latest?;
    let recorded_day = stamp.with_timezone(&Utc).date_naive();
    let window = recorded_day.checked_sub_days(Days::new(7))?;
    if stamp > now || (now - stamp).num_hours() >= 48 || since.is_some_and(|since| window < since) {
        return None;
    }
    reading
}

fn runner_change(current: Option<f64>, baseline: Option<f64>) -> Option<f64> {
    let start = baseline.filter(|start| *start > 0.0)?;
    let current = current.filter(|v| *v >= 0.0)?;
    let change = current / start * 100.0 - 100.0;
    change.is_finite().then_some(change)
}

pub fn guards(report: &mut Value, saved: &Value) {
    let change = runner_change(
        report["runner_minutes_per_merge"].as_f64(),
        saved["runner_minutes_per_merge"].as_f64(),
    );
    set(report, "runner_minutes_over_start_percent", change);
    report["runner_guard_red"] = change.map_or(json!(NO_DATA), |v| json!(u8::from(v > 25.0)));
    let size = report["lines_per_merge"]
        .as_f64()
        .zip(saved["lines_per_merge"].as_f64().filter(|v| *v > 0.0));
    let cost = report["cost_per_merge"]
        .as_f64()
        .zip(saved["cost_per_merge"].as_f64())
        .filter(|&(now, start)| now >= 0.0 && start > 0.0);
    report["cost_guard_red"] = match (size, cost) {
        (Some((now, start)), _) if now * 100.0 < start * 80.0 => json!(1),
        (Some(_), Some((now, start))) => json!(u8::from(now >= start)),
        _ => json!(NO_DATA),
    };
}

fn starts(
    report: &mut Value,
    root: &Path,
    since: NaiveDate,
    today: NaiveDate,
) -> Option<BTreeSet<NaiveDate>> {
    let rows = data::read_jsonl(root, STARTS)
        .map_err(|_| {
            report["days_reason"] = json!("could not read work starts");
        })
        .ok()?;
    let mut opened = BTreeSet::new();
    let times = rows.iter().filter_map(|row| {
        let date = NaiveDate::from_num_days_from_ce_opt(i32::try_from(row["day"].as_i64()?).ok()?)?;
        let result = row["result"].as_u64()?;
        if !(since..=today).contains(&date) {
            return None;
        }
        if result == 1 {
            opened.insert(date);
        }
        Some(result)
    });
    let (good, tried) = times.fold((0u64, 0u64), |(good, tried), result| {
        (
            good + u64::from(result == 1),
            tried + u64::from(result <= 1),
        )
    });
    if tried > 0 {
        if report["work_starts_ok"] == NO_DATA {
            set(report, "work_starts_ok", Some(good));
        }
        if report["start_ok_percent"] == NO_DATA {
            set(
                report,
                "start_ok_percent",
                percent(good as f64, tried as f64),
            );
        }
    }
    Some(opened)
}

fn start_tokens(
    root: &Path,
    first: NaiveDate,
    last: NaiveDate,
    metrics: &mut Value,
) -> Option<&'static str> {
    let (sessions, note) = rust31::session_ids(root, Some(first..=last));
    if note.is_some() {
        return Some("could not read the work session register");
    }
    let report = careerbrew_day::token_use::report(&careerbrew_day::token_use::Input {
        claude: rust31::host("CLAUDE_CONFIG_DIR", ".claude", "projects"),
        codex: rust31::host("CODEX_HOME", ".codex", "sessions"),
        days: rust31::work_days(root, first, last),
        sessions,
        since: first,
        zone: data::local_zone(root),
    });
    let (missing, reading) = report.measured_start(last);
    if metrics["start_tokens_missing_chats"] == NO_DATA {
        metrics["start_tokens_missing_chats"] = json!(missing);
    }
    set(metrics, "start_tokens", reading.ok());
    reading.err()
}

fn baseline_read(root: &Path) -> Option<Value> {
    let mut value = data::read_json(root, BASELINE, Value::Null).ok()?;
    if value["from"] != FIRST || value["through"] != LAST {
        return None;
    }
    // Keep fields written by newer versions on disk. Only known metrics may leave the store.
    let metrics = value["metrics"].as_object_mut()?;
    for &field in FIELDS {
        let entry = metrics.entry(field).or_insert_with(|| json!(NO_DATA));
        if !(entry.is_number()
            || entry.as_str() == Some(NO_DATA)
            || (field == "surface"
                && entry.as_object().is_some_and(|surface| {
                    surface.len() == 5
                        && ["groups", "views", "skills", "commands", "actions"]
                            .iter()
                            .all(|name| surface.get(*name).is_some_and(Value::is_u64))
                })))
        {
            return None;
        }
    }
    Some(value)
}

pub(super) fn chat_reader(root: &Path) -> impl Fn(&[&str]) -> work_measure_chats::Reading<Value> {
    let program = if careerbrew_vault::test_home::is_marked(root) {
        None
    } else {
        super::rust28b::start::which("agentsview")
    };
    archive_reader(program, Duration::from_secs(600), Duration::from_secs(5))
}

/// All pages and batches in one archive scan share this deadline.
pub fn archive_reader(
    program: Option<PathBuf>,
    budget: Duration,
    retry_delay: Duration,
) -> impl Fn(&[&str]) -> work_measure_chats::Reading<Value> {
    use careerbrew_sources::transport::{read_tool_status, NoAnswer};
    use work_measure_chats::{BAD, MISSING, TIMEOUT};
    let deadline = Instant::now() + budget;
    move |args| {
        let mut failures = 0;
        loop {
            let program = program
                .as_deref()
                .filter(|path| path.is_file())
                .ok_or(MISSING)?;
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Err(TIMEOUT);
            }
            let mut command = Command::new(program);
            command
                .args(args)
                .env("AGENTSVIEW_NO_DAEMON", "1")
                .env("TZ", "UTC");
            let limit = remaining.min(Duration::from_secs(30));
            let started = Instant::now();
            match read_tool_status(command, limit) {
                Ok((status, stdout)) if status.success() => {
                    return serde_json::from_str(&stdout).map_err(|_| BAD);
                }
                Ok((status, _)) if status.code() == Some(69) => {}
                Err(NoAnswer::Unfinished) if started.elapsed() >= limit => {}
                _ => {
                    failures += 1;
                    if failures >= 3 {
                        return Err(BAD);
                    }
                }
            }
            let left = deadline.saturating_duration_since(Instant::now());
            std::thread::sleep(left.min(retry_delay));
        }
    }
}

fn cost_report(source: &Path, delivered: Option<u64>, report: &mut Value) -> Option<()> {
    let rows: Value =
        serde_json::from_slice(&std::fs::read(source.join("cost-by-session.json")).ok()?).ok()?;
    let rows = rows.as_object()?;
    if rows.is_empty() {
        return None;
    }
    let (mut cost, mut coordinator) = (0.0, 0.0);
    for row in rows.values() {
        let total = row["cost"].as_f64().filter(|n| *n >= 0.0)?;
        cost += total;
        if report["coordinator_percent"] == NO_DATA && row["role"].as_str() == Some("coordinator") {
            coordinator += total;
        }
    }
    if report["coordinator_percent"] == NO_DATA && rows.values().all(|row| row["role"].is_string())
    {
        set(report, "coordinator_percent", percent(coordinator, cost));
    }
    if report["cost_per_merge"] == NO_DATA {
        set(
            report,
            "cost_per_merge",
            delivered.filter(|n| *n > 0).map(|n| cost / n as f64),
        );
    }
    Some(())
}

fn delivery_count(
    receipt: Option<&Value>,
    first: NaiveDate,
    last: NaiveDate,
) -> work_measure_chats::Reading<u64> {
    match receipt.and_then(|r| work_measure_changes::delivered(r, first, last)) {
        None => Err(work_measure_chats::NO_DELIVERY),
        Some(0) => Err(work_measure_chats::ZERO_DELIVERIES),
        Some(count) => Ok(count),
    }
}

fn delivery_receipt(
    tooling: Option<&Path>,
    archive: Option<&Path>,
    first: NaiveDate,
    last: NaiveDate,
) -> Option<Value> {
    if first > last {
        return None;
    }
    if let Some(archive) = archive {
        match std::fs::read(archive) {
            Ok(bytes) => return serde_json::from_slice(&bytes).ok(),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => return None,
        }
    }
    let script = tooling?.join("token-usage.mjs");
    let range = format!("{first}..{last}");
    counter_with_timeout(
        Path::new("node"),
        &[script.to_str()?, "--delivered", &range, "--json"],
        Duration::from_secs(180),
    )
}

fn waiting_changes(name: &str, today: NaiveDate) -> Option<u64> {
    let cutoff = today.checked_sub_days(Days::new(7))?;
    let query = format!("q=repo:{name} is:pr is:open created:<{cutoff}");
    let result = counter(
        Path::new("gh"),
        &[
            "api",
            "search/issues",
            "--hostname",
            "github.com",
            "--method",
            "GET",
            "-f",
            "per_page=1",
            "-f",
            &query,
        ],
    )?;
    if result["incomplete_results"] != false {
        return None;
    }
    result["total_count"].as_u64()
}

fn main_red(name: &str, today: NaiveDate) -> Option<u64> {
    let from = today.checked_sub_days(Days::new(7))?;
    let since = format!("created=>={}", from.pred_opt()?);
    let result = counter(
        Path::new("gh"),
        &[
            "api",
            &format!("repos/{name}/actions/workflows/ci.yml/runs"),
            "--paginate",
            "--slurp",
            "--hostname",
            "github.com",
            "--method",
            "GET",
            "-f",
            "branch=main",
            "-f",
            "event=push",
            "-f",
            "per_page=100",
            "-f",
            &since,
        ],
    )?;
    red_pages(result.as_array()?, today)
}

fn red_pages(pages: &[Value], today: NaiveDate) -> Option<u64> {
    let from = today.checked_sub_days(Days::new(7))?;
    let count = pages.first()?["total_count"].as_u64()?;
    let mut ids = BTreeSet::new();
    let mut runs = Vec::new();
    for page in pages {
        if page["total_count"].as_u64()? != count {
            return None;
        }
        for run in page["workflow_runs"].as_array()? {
            if !ids.insert(run["id"].as_u64()?) {
                return None;
            }
            run["head_sha"].as_str()?;
            run["status"].as_str()?;
            runs.push(run);
        }
    }
    if count != runs.len() as u64 {
        return None;
    }
    let mut previous = None;
    let mut changes = 0;
    let mut seen = BTreeSet::new();
    // GitHub returns newest first. Keep the current conclusion for each push.
    for run in runs
        .iter()
        .filter(|run| run["status"] == "completed")
        .filter(|run| seen.insert(run["head_sha"].as_str()))
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
    {
        let timestamp = run["created_at"].as_str()?;
        let date = careerbrew_vault::clock::aware_at(timestamp)?.date_naive();
        let failed = match run["conclusion"].as_str()? {
            "success" => false,
            "failure" => true,
            _ => continue,
        };
        if date >= from && previous == Some(false) && failed {
            changes += 1;
        }
        if previous.is_none() && date >= from && failed {
            return None;
        }
        previous = Some(failed);
    }
    previous.map(|_| changes)
}

const START_FIELDS: &[&str] = &[
    "start_ok_percent",
    "work_starts_ok",
    "study_days",
    "start_tokens",
    "surface",
    "long_chat_percent",
    "lines_per_merge",
    "owner_minutes_week",
    "runner_minutes_per_merge",
    "cost_per_merge",
    "coordinator_percent",
];

fn metric_text(value: &Value) -> String {
    value
        .as_str()
        .map_or_else(|| value.to_string(), str::to_owned)
}

fn explain_missing(report: &mut Value, frozen: bool) {
    let Some(fields) = report.as_object_mut() else {
        return;
    };
    let missing = fields
        .iter()
        .filter(|(_, v)| *v == NO_DATA)
        .map(|(k, _)| k.clone())
        .collect::<Vec<_>>();
    for key in missing {
        let reason = match key.as_str() {
            "board_text_percent" => "board text measurement is not available",
            _ if frozen => "no saved start value",
            "start_ok_percent" | "work_starts_ok" => {
                "no readable work start receipts in this period"
            }
            "main_red" => "missing deployment date, incomplete CI pages or unknown initial status",
            "waiting_changes" => "no complete list of waiting changes",
            "bad_merge_percent" => {
                "no merges with seven days of follow-up or incomplete local main history"
            }
            "tokens_per_merge" => {
                "token counter unavailable, timed out after 120 seconds or missing a complete week"
            }
            "owner_minutes_week" => {
                "owner counter unavailable, timed out after 120 seconds or missing a complete week"
            }
            "runner_minutes_per_merge" => "no readable runner receipt from the last 48 hours",
            "runner_guard_red" | "runner_minutes_over_start_percent" => {
                "need current and saved runner minutes"
            }
            "cost_guard_red" => "need comparable cost and size readings",
            "surface" => "cannot read the feature inventory",
            "inside_percent" => "no eligible deployment receipts",
            "leak_findings" => "no complete repository scan",
            "repeat_right_percent" => "no subject answered on two different days",
            "revert_tested" => "no successful rollback receipt",
            "update_seconds" => "no timed update in this period",
            "unpriced_chats" | "unpriced_token_percent" => "no complete token pricing breakdown",
            "coordinator_percent"
            | "stuck_minutes"
            | "start_tokens"
            | "start_tokens_missing_chats" => "no chat window for this deployment",
            "study_days" => "no readable study history",
            "days" => "no deployment date or work starts",
            "coordinator_chats" => "no coordinator count recorded",
            "handover_on_board" => "no board handover receipt",
            "repairs_ok" | "work_days_ok" | "days_behind" | "stale_starts" => {
                "no workday outcome recorded"
            }
            "items_lost" | "extra_taps" | "draft_sources" | "facts_lost" => {
                "no review counts recorded"
            }
            "taught_twice" | "score_files" => "run work measure --step 12 for lesson scores",
            "met" | "decided" => "no evaluation receipt",
            _ => "no reading recorded for this period",
        };
        fields
            .entry(format!("{key}_reason"))
            .or_insert_with(|| json!(format!("{key}: {reason}")));
    }
}

fn attach_baseline(report: &mut Value, baseline: Option<&Value>) {
    let open = START_FIELDS
        .iter()
        .filter(|&&key| baseline.is_none_or(|b| b["metrics"][key] == NO_DATA))
        .count();
    report["baseline_open"] = json!(open);
    report["baseline_saved"] = json!(u8::from(open < START_FIELDS.len()));
    if let Some(saved) = baseline {
        let mut metrics = measure_slots();
        for &key in FIELDS {
            metrics[key] = saved["metrics"][key].clone();
        }
        explain_missing(&mut metrics, true);
        report["baseline"] = json!({"from":FIRST,"through":LAST,"metrics":metrics});
        if let Some(reason) = work_study::saved_problem(saved) {
            report["baseline"]["study_days_reason"] = json!(reason);
        }
    }
}

fn save_baseline(
    ctx: &Ctx,
    source: &Path,
    repo: Option<&Path>,
    saved: Option<Value>,
) -> Option<(Value, Value)> {
    let mut baseline = saved.unwrap_or_else(
        || json!({"from":FIRST,"through":LAST,"metrics":measure_slots(),"cohort":null}),
    );
    let first: NaiveDate = FIRST.parse().ok()?;
    let last: NaiveDate = LAST.parse().ok()?;
    let previous_problem = baseline["study_days_reason"].clone();
    let mut report = baseline["metrics"].clone();
    if report["start_ok_percent"] == NO_DATA || report["work_starts_ok"] == NO_DATA {
        let _ = starts(&mut report, &ctx.root, first, last);
    }
    if report["study_days"] == NO_DATA || baseline.get("study_days_reason").is_some() {
        let study = work_study::read(&ctx.root, first, last);
        report["study_days"] = study
            .days
            .map(Value::from)
            .unwrap_or_else(|| json!(NO_DATA));
        if let Some(reason) = study.problem {
            baseline["study_days_reason"] = json!(reason);
        } else {
            baseline.as_object_mut()?.remove("study_days_reason");
        }
    }
    let mut reasons = json!({});
    if report["start_tokens"] == NO_DATA {
        if let Some(reason) = start_tokens(&ctx.root, first, last, &mut report) {
            reasons["start_tokens_reason"] = json!(reason);
        }
    }
    if report["surface"] == NO_DATA {
        set(
            &mut report,
            "surface",
            repo.and_then(|repo| work_measure_surface::read(repo, ctx.reg)),
        );
    }
    let inventory = Checkouts::load(&ctx.root);
    let receipt = (report["lines_per_merge"] == NO_DATA || report["cost_per_merge"] == NO_DATA)
        .then(|| {
            delivery_receipt(
                inventory.tooling.as_deref(),
                Some(&source.join("delivered-changes.json")),
                first,
                last,
            )
        })
        .flatten();
    if let Some(reason) = work_study::saved_problem(&baseline) {
        reasons["study_days_reason"] = json!(reason);
    }
    let delivered = delivery_count(receipt.as_ref(), first, last);
    let need_cost = report["cost_per_merge"] == NO_DATA;
    let need_share = report["long_chat_percent"] == NO_DATA;
    let today = careerbrew_teacher::now_utc(&ctx.root).date_naive();
    let recent = (today.checked_sub_days(Days::new(7))?, today.pred_opt()?);
    let archive = (need_share || (need_cost && delivered.is_ok())).then(|| {
        work_measure_chats::Archive::load(
            (first, last),
            need_share.then_some(recent),
            true,
            chat_reader(&ctx.root),
        )
    });
    let viewer = || {
        archive
            .as_ref()
            .ok_or(work_measure_chats::NO_DELIVERY)?
            .as_ref()
            .map_err(|e| *e)
    };
    let mut fallback = None;
    if let Ok(chats) = viewer() {
        if need_cost && need_share || report["unpriced_chats"] == NO_DATA {
            chats.report_coverage(&mut report);
        }
    }
    if need_cost {
        let cost = delivered.and_then(|count| viewer()?.cost_per_merge(count));
        match cost {
            Ok(value) => {
                report["cost_per_merge"] = json!(value);
                baseline["cost_source"] = json!("agentsview");
            }
            Err(reason) => {
                reasons["cost_per_merge_reason"] = json!(reason);
                if matches!(
                    reason,
                    work_measure_chats::MISSING | work_measure_chats::NO_COST
                ) {
                    fallback = delivered.ok();
                }
            }
        }
    }
    if fallback.is_some() || report["coordinator_percent"] == NO_DATA {
        let _ = cost_report(source, fallback, &mut report);
        if fallback.is_some() && report["cost_per_merge"].is_number() {
            baseline["cost_source"] = json!("file");
            reasons.as_object_mut()?.remove("cost_per_merge_reason");
        }
    }
    if need_share {
        match viewer().and_then(work_measure_chats::Archive::freeze) {
            Ok((value, cohort)) => {
                report["long_chat_percent"] = json!(value);
                baseline["cohort"] = cohort;
            }
            Err(reason) => reasons["long_chat_percent_reason"] = json!(reason),
        }
    }
    if report["lines_per_merge"] == NO_DATA {
        let size = repo
            .zip(receipt.as_ref())
            .ok_or("checkout or delivery receipt unavailable")
            .and_then(|(repo, r)| work_measure_changes::median(&inventory, repo, r, first, last));
        match size {
            Ok(lines) => report["lines_per_merge"] = json!(lines),
            Err(reason) => reasons["lines_per_merge_reason"] = json!(reason),
        }
    }
    if report["owner_minutes_week"] == NO_DATA {
        let owner = inventory
            .tooling
            .as_deref()
            .and_then(owner_weeks)
            .and_then(|weeks| owner_average(&weeks, first, last));
        set(&mut report, "owner_minutes_week", owner);
    }
    if report["runner_minutes_per_merge"] == NO_DATA {
        let runner = last.and_hms_opt(23, 59, 59).and_then(|through| {
            let archive = std::fs::read_to_string(source.join("metrics-last-sent.jsonl")).ok()?;
            runner_minutes(
                &archive,
                Some(last.checked_sub_days(Days::new(7))?),
                through.and_utc().fixed_offset(),
            )
        });
        set(&mut report, "runner_minutes_per_merge", runner);
    }
    // A partial study count is provisional until the study reader clears its reason.
    // Keep all completed values even when a reader refreshes related fields.
    for (key, value) in baseline["metrics"].as_object()? {
        let partial_study = key == "study_days" && !previous_problem.is_null();
        if value != NO_DATA && !partial_study {
            report[key] = value.clone();
        }
    }
    if report != baseline["metrics"] || previous_problem != baseline["study_days_reason"] {
        baseline["metrics"] = report;
        data::write_json(&ctx.root, BASELINE, &baseline).ok()?;
    }
    if START_FIELDS
        .iter()
        .all(|key| baseline["metrics"][key] == NO_DATA)
    {
        return Some((baseline, reasons));
    }
    let saved = baseline_read(&ctx.root)?;
    (saved == baseline).then_some((saved, reasons))
}

const PLAN_ISSUES: [u32; 14] = [
    3159, 3158, 3160, 3161, 3162, 3163, 3164, 3165, 3166, 3167, 3168, 3169, 3170, 3171,
];

const DAMAGED_MERGES: &str =
    "merges.json is damaged and was left unchanged. Restore it from a backup and retry.";

fn merge_rows(root: &Path) -> Result<Value, &'static str> {
    use careerbrew_vault::{atomic::StoreError, canon::Canon};
    const READ: &str =
        "cannot read merges.json. It was left unchanged. Check the data key and read permissions, then retry.";
    // The tutor helper erases the difference between storage and JSON errors.
    let saved = data::context()
        .map_err(|_| READ)?
        .store()
        .read_json(&root.join(MERGES), Canon::List(Vec::new()), false)
        .map_err(|error| match error {
            StoreError::Codec("json") | StoreError::Utf8 => DAMAGED_MERGES,
            _ => READ,
        })?;
    let rows = careerbrew_setup::value::from_canon(&saved);
    rows.as_array()
        .ok_or(DAMAGED_MERGES)?
        .iter()
        .all(|row| {
            row["step"].as_u64().is_some_and(|n| n < 14)
                && day(&row["day"]).is_some()
                && work_measure_changes::sha(&row["commit"]).is_some()
                && row["merged_at"].is_i64()
                && matches!(row.get("inside"), Some(Value::Bool(_) | Value::Null))
        })
        .then_some(rows)
        .ok_or(DAMAGED_MERGES)
}

struct HistoryEntry<'a> {
    parents: Vec<&'a str>,
    timestamp: i64,
    matches: bool,
}

fn deployed_merges(repo: &Path, issue: u32) -> Result<Vec<(String, i64)>, &'static str> {
    use work_measure_changes::git;
    const HISTORY: &str = "cannot read local history. Restore the careerbrew checkout and retry.";
    const MAIN: &str = "checkout is not on main. Deploy careerbrew from main and retry.";
    // Resolve the range without a separate log walk. A young repo has no HEAD~300.
    let refs = git(repo, &["rev-parse", "--revs-only", "HEAD", "HEAD~300"]).ok_or(HISTORY)?;
    let mut refs = refs.lines();
    let head = refs.next().ok_or(HISTORY)?;
    let boundary = refs.next().map(|sha| format!("^{sha}"));
    let mut args = vec![
        "log",
        "--topo-order",
        "--no-show-signature",
        "-z",
        "--format=%H %ct %P%n%B",
        "origin/main",
    ];
    args.extend(boundary.as_deref());
    args.push("--");
    let log = git(repo, &args).ok_or(MAIN)?;
    let reference = format!("Refs #{issue}");
    let tag = format!("(#{issue})");
    let title = regex::Regex::new(concat!(
        r"^(?:test|docs|fix|feat|chore|perf|ci|refactor|build|style|security)",
        r"(?:\([^()]+\))?: \S.*?((?: \(#[0-9]+\))+)$"
    ))
    .map_err(|_| HISTORY)?;
    let mut graph = std::collections::HashMap::new();
    let mut tip = None;
    for record in log.split_terminator('\0') {
        let (header, message) = record.split_once('\n').ok_or(HISTORY)?;
        let mut fields = header.split_whitespace();
        let sha = fields.next().ok_or(HISTORY)?;
        tip.get_or_insert(sha);
        let timestamp = fields.next().and_then(|n| n.parse().ok()).ok_or(HISTORY)?;
        let matches = message.lines().enumerate().any(|(i, line)| {
            let line = line.trim();
            if line == reference {
                return true;
            }
            let subject = if i == 0 {
                line
            } else if let Some(item) = line.strip_prefix("* ").or_else(|| line.strip_prefix("- ")) {
                item
            } else {
                return false;
            };
            title
                .captures(subject)
                .is_some_and(|parts| parts[1].contains(&tag))
        });
        graph.insert(
            sha,
            HistoryEntry {
                parents: fields.collect(),
                timestamp,
                matches,
            },
        );
    }
    // Deployments may be detached and behind main. Skip everything newer.
    let mut deployed = Vec::new();
    while let Some(sha) = tip {
        let Some(entry) = graph.get(sha) else { break };
        if sha == head || !deployed.is_empty() {
            deployed.push(sha);
        }
        tip = entry.parents.first().copied();
    }
    if deployed.is_empty() {
        return Err(MAIN);
    }
    // Oldest first assigns shared ancestors to the first merge that brought them in.
    let mut found = Vec::new();
    for sha in deployed.into_iter().rev() {
        let timestamp = graph[sha].timestamp;
        let mut stack = vec![sha];
        let mut matched = false;
        while let Some(id) = stack.pop() {
            if let Some(entry) = graph.remove(id) {
                matched |= entry.matches;
                stack.extend(entry.parents);
            }
        }
        if matched {
            found.push((sha.to_owned(), timestamp));
        }
    }
    if found.is_empty() {
        return Err("no merge names this step in the last 300 main commits. The merge may be older or the checkout may be shallow. Check the step number and the available local history.");
    }
    Ok(found)
}

fn record_merge(
    root: &Path,
    repo: Option<&Path>,
    step: i64,
    today: NaiveDate,
) -> Result<(), &'static str> {
    let issue = usize::try_from(step)
        .ok()
        .and_then(|i| PLAN_ISSUES.get(i))
        .ok_or("unknown step. Use --record-merge with a number from 0 to 13.")?;
    let found = deployed_merges(
        repo.ok_or("missing careerbrew checkout. Deploy main and retry.")?,
        *issue,
    )?;
    let task = format!("careerbrew#{issue}");
    let first = std::env::var_os("HOME")
        .map(PathBuf::from)
        .and_then(|home| std::fs::read_to_string(home.join(".local/state/revamp/workers.tsv")).ok())
        .and_then(|receipt| {
            receipt
                .lines()
                .filter_map(|line| {
                    let fields: Vec<_> = line.split('\t').collect();
                    match fields.as_slice() {
                        [date, _, name, "working"] if *name == task => {
                            date.parse::<NaiveDate>().ok()
                        }
                        _ => None,
                    }
                })
                .min()
        });
    let zone = data::local_zone(root);
    const WRITE: &str = "cannot save merges.json. Check write permissions and retry.";
    let _lock = careerbrew_vault::lock::acquire_parent(&root.join(MERGES)).map_err(|_| WRITE)?;
    let mut rows = merge_rows(root)?;
    let list = rows.as_array_mut().ok_or(DAMAGED_MERGES)?;
    let before = list.len();
    for (commit, timestamp) in found {
        if list
            .iter()
            .any(|row| row["step"] == step && row["commit"] == commit)
        {
            continue;
        }
        let date = DateTime::from_timestamp(timestamp, 0)
            .ok_or("invalid merge date. Check the local history.")?
            .with_timezone(&zone)
            .date_naive();
        let inside = first.filter(|_| date <= today).map(|start| start <= date);
        list.push(json!({
            "step": step, "day": date.to_string(), "commit": commit,
            "merged_at": timestamp, "inside": inside,
        }));
    }
    if list.len() != before {
        data::write_json(root, MERGES, &rows).map_err(|_| WRITE)?;
    }
    Ok(())
}

fn first_day(root: &Path, step: Option<i64>, today: NaiveDate) -> Option<NaiveDate> {
    match step {
        None => today.checked_sub_days(Days::new(7)),
        Some(step) => merge_rows(root)
            .ok()?
            .as_array()?
            .iter()
            .filter(|row| row["step"].as_i64() == Some(step))
            .filter_map(|row| day(&row["day"]))
            .min(),
    }
}

fn handover_days(ctx: &Ctx, since: Option<NaiveDate>, today: NaiveDate) -> Result<usize, String> {
    use careerbrew_workday::task_board::{Kind, Record};
    use std::collections::{BTreeMap, HashMap, HashSet};
    let since = since.ok_or("no step 4 deployment date")?;
    let vault = careerbrew_vault::transfer::Context::from_env()
        .map_err(|_| "cannot read the encrypted store")?;
    let store = vault.store();
    let notes = super::work_chat::saved_notes(ctx, &store)?;
    let board = super::work_board::history(ctx, &store)?;
    let zone = data::local_zone(&ctx.root);
    let mut days = BTreeMap::<NaiveDate, bool>::new();
    let mut count = |at: &str, covered: bool| -> Result<(), String> {
        let date = careerbrew_vault::clock::aware_at(at)
            .ok_or("damaged handover time")?
            .with_timezone(&zone)
            .date_naive();
        if (since..today).contains(&date) {
            *days.entry(date).or_insert(true) &= covered;
        }
        Ok(())
    };
    // Replay all claims, including those already held at deployment. Compare
    // positions, not timestamps. An exceptional post by a third party does
    // not certify that the previous worker handed over.
    let mut holders = HashMap::<&str, &Record>::new();
    let mut posts = HashMap::<&str, &Record>::new();
    let mut receipts = HashSet::new();
    for r in board.records() {
        let task = r.task.as_str();
        match r.kind {
            Kind::Claim => {
                let post = posts.remove(task);
                if let Some(old) = holders.insert(task, r) {
                    if old.chat != r.chat {
                        if let Some(post) = post {
                            count(&post.at, true)?;
                        } else {
                            count(&r.at, false)?;
                        }
                    }
                }
            }
            Kind::Finished => {
                holders.remove(task);
                posts.remove(task);
            }
            Kind::Handover if holders.get(task).is_some_and(|h| h.chat == r.chat) => {
                posts.insert(task, r);
                receipts.insert((task, r.chat.as_str(), r.at.as_str(), r.text.as_str()));
            }
            _ => {}
        }
    }
    for row in notes {
        // The note and its paired board post share the exact saved time.
        let field = |k: &str| row[k].as_str().unwrap_or_default();
        let task = format!("issue:{}#{}", field("repository"), row["issue"]);
        let saved = field("saved");
        count(
            saved,
            receipts.contains(&(task.as_str(), field("chat"), saved, field("text"))),
        )?;
    }
    if days.is_empty() {
        return Err("no handover on a complete day since deployment".into());
    }
    Ok(days.values().rev().take_while(|ok| **ok).count())
}

fn inside(root: &Path, since: NaiveDate, today: NaiveDate) -> Option<f64> {
    let rows = merge_rows(root).ok()?;
    let mut taken = 0;
    let mut all = 0;
    for row in rows.as_array()? {
        let date = day(&row["day"])?;
        if !(since..=today).contains(&date) || row["outside_repair"] == true {
            continue;
        }
        taken += u64::from(row["inside"].as_bool()?);
        all += 1;
    }
    percent(taken as f64, f64::from(all))
}

fn shared_readings(
    inventory: &Checkouts,
    report: &mut Value,
    ctx: &Ctx,
    repo: Option<&Path>,
    window: work_measure_chats::Window,
    baseline: Option<&Value>,
) {
    use work_measure_chats::{window_reason, Archive, NO_BASELINE, NO_DELIVERY};
    let read = chat_reader(&ctx.root);
    let (since, through) = window;
    let archive = std::env::var_os("REVAMP_DELIVERED_CHANGES")
        .filter(|path| !path.is_empty())
        .map(PathBuf::from)
        .or_else(|| runner_receipt().map(|path| path.with_file_name("delivered-changes.json")));
    let (delivered, size, chats) = std::thread::scope(|scope| {
        let load = scope.spawn(|| {
            let paths = inventory.measured_paths(repo);
            let chats = Archive::load_for(window, None, true, &paths, &read)?;
            let stuck = chats.long_silence(window, repo, &read);
            Ok((chats, stuck))
        });
        let receipt = delivery_receipt(
            inventory.tooling.as_deref(),
            archive.as_deref(),
            since,
            through,
        );
        let delivered = delivery_count(receipt.as_ref(), since, through);
        let size = repo
            .ok_or(work_measure_changes::NO_ORIGIN)
            .and_then(|repo| {
                delivered?;
                work_measure_changes::median(
                    inventory,
                    repo,
                    receipt.as_ref().ok_or(NO_DELIVERY)?,
                    since,
                    through,
                )
            });
        (
            delivered,
            size,
            load.join().unwrap_or(Err(work_measure_chats::BAD)),
        )
    });
    match size {
        Ok(lines) => report["lines_per_merge"] = json!(lines),
        Err(reason) => report["lines_per_merge_reason"] = json!(window_reason(window, reason)),
    }
    let group = baseline
        .and_then(|b| b.get("cohort"))
        .filter(|v| v.is_array());
    let board = work_measure_chats::measurement_board(super::work_brief::legacy(), || {
        careerbrew_vault::transfer::Context::from_env()
            .map_err(|_| "cannot read the encrypted board".to_owned())
            .and_then(|vault| super::work_board::history(ctx, &vault.store()))
    });
    work_measure_chats::report_stops(
        board,
        window,
        chats.as_ref().map(|(a, _)| a).map_err(|e| *e),
        &read,
        report,
    );
    report["long_silence_minutes"] = json!(NO_DATA);
    let chats = chats.map(|(archive, stuck)| {
        match stuck {
            Ok(minutes) => report["long_silence_minutes"] = json!(minutes),
            Err(reason) => report["long_silence_minutes_reason"] = json!(reason),
        }
        archive.report_coverage(report);
        archive
    });
    match &chats {
        Ok(archive) => match archive.coordinator() {
            Ok(share) => report["coordinator_percent"] = json!(share),
            Err(reason) => report["coordinator_percent_reason"] = json!(reason),
        },
        Err(reason) => {
            for key in [
                "coordinator_percent",
                "long_silence_minutes",
                "unpriced_chats",
                "unpriced_token_percent",
            ] {
                report[format!("{key}_reason")] = json!(reason);
            }
        }
    }
    match delivered.and_then(|count| chats.as_ref().map_err(|e| *e)?.cost_per_merge(count)) {
        Ok(cost) => report["cost_per_merge"] = json!(cost),
        Err(reason) => report["cost_per_merge_reason"] = json!(window_reason(window, reason)),
    }
    match group
        .ok_or(NO_BASELINE)
        .and_then(|ids| chats.as_ref().map_err(|e| *e)?.current(ids))
        .and_then(|reading| {
            report["long_chats_not_listed"] = json!(reading.not_listed);
            reading.percent
        }) {
        Ok(share) => report["long_chat_percent"] = json!(share),
        Err(reason) => report["long_chat_percent_reason"] = json!(window_reason(window, reason)),
    }
}

fn report(
    ctx: &Ctx,
    repo: Option<&Path>,
    since: Option<NaiveDate>,
    today: NaiveDate,
    read_shared: bool,
    step: Option<i64>,
    baseline: Option<Value>,
) -> Value {
    let step_window = step.is_some();
    let mut report = measure_slots();
    let study_step = read_shared && step == Some(3);
    if study_step {
        report["repeat_answers"] = json!(NO_DATA);
    }
    attach_baseline(&mut report, baseline.as_ref());
    if repo.is_some_and(super::rust28b::start::work_hold::tested) {
        report["revert_tested"] = json!(1);
    }
    if let Some(row) = super::rust28b::start::work_update::record(&ctx.root) {
        if day(&row["day"]).is_some_and(|at| at <= today && since.is_none_or(|s| at >= s)) {
            set(&mut report, "update_seconds", row["seconds"].as_f64());
        }
    }
    set(
        &mut report,
        "surface",
        repo.and_then(|repo| work_measure_surface::read(repo, ctx.reg)),
    );
    if let Some(since) = since {
        let opened = starts(&mut report, &ctx.root, since, today);
        if step == Some(3) {
            set(
                &mut report,
                "days",
                opened
                    .as_ref()
                    .filter(|dates| !dates.is_empty())
                    .map(BTreeSet::len),
            );
        } else {
            set(
                &mut report,
                "days",
                (today >= since).then(|| (today - since).num_days()),
            );
        }
        if study_step && opened.is_none() {
            for field in ["study_days", "repeat_answers", "repeat_right_percent"] {
                report[format!("{field}_reason")] = report["days_reason"].clone();
            }
        } else {
            let dates = opened.as_ref().filter(|_| study_step);
            let study = work_study::read_window(&ctx.root, since, today, dates);
            set(&mut report, "study_days", study.days);
            set(&mut report, "repeat_right_percent", study.repeat_right);
            if study_step {
                set(&mut report, "repeat_answers", study.repeat_answers);
            }
            if let Some(problem) = study.problem {
                for field in ["study_days", "repeat_right_percent", "repeat_answers"] {
                    if report.get(field).is_some() {
                        report[format!("{field}_reason")] = json!(problem);
                    }
                }
            }
        }
        set(
            &mut report,
            "inside_percent",
            inside(&ctx.root, since, today),
        );
        match super::work_rank::goal_share(ctx, since, today) {
            Some(Ok((all, other))) => {
                report["goal_percent"] = json!(all);
                report["goal_percent_without_rebuild"] = json!(other);
            }
            Some(Err(reason)) => {
                for field in ["goal_percent", "goal_percent_without_rebuild"] {
                    report[format!("{field}_reason")] = json!(reason);
                }
            }
            None => {
                for field in ["goal_percent", "goal_percent_without_rebuild"] {
                    report[format!("{field}_reason")] =
                        json!(format!("{field}: no plan starts recorded yet"));
                }
            }
        }
        if read_shared {
            let now = careerbrew_teacher::now_utc(&ctx.root);
            let cutoff = step_window.then_some(since);
            let inventory = Checkouts::load(&ctx.root);
            std::thread::scope(|scope| {
                let counters =
                    scope.spawn(|| tooling_numbers(inventory.tooling.as_deref(), cutoff, now));
                let name = repo.and_then(work_measure_changes::origin);
                let live = inventory.tooling.is_some()
                    && !careerbrew_vault::test_home::is_marked(&ctx.root);
                let github = scope.spawn(move || {
                    name.map(|name| {
                        if !live {
                            return (None, None);
                        }
                        std::thread::scope(|jobs| {
                            let red = jobs.spawn(|| main_red(&name, today));
                            (
                                waiting_changes(&name, today),
                                red.join().unwrap_or_default(),
                            )
                        })
                    })
                });
                let utc = now.date_naive();
                let from = if step_window {
                    Some(since)
                } else {
                    utc.checked_sub_days(Days::new(7))
                };
                if let Some(window) = from.zip(utc.pred_opt()) {
                    shared_readings(
                        &inventory,
                        &mut report,
                        ctx,
                        repo,
                        window,
                        baseline.as_ref(),
                    );
                }
                let runner = runner_receipt()
                    .and_then(|path| std::fs::read_to_string(path).ok())
                    .and_then(|text| runner_minutes(&text, cutoff, now));
                set(&mut report, "runner_minutes_per_merge", runner);

                if let Some((first, until)) = work_measure_changes::repair_window(utc, cutoff) {
                    set(
                        &mut report,
                        "bad_merge_percent",
                        repo.and_then(|path| {
                            work_measure_changes::bad_merges(path, first, until, now.timestamp())
                        }),
                    );
                    if !step_window && report["bad_merge_percent"] == NO_DATA {
                        report["bad_merge_percent_reason"] = json!("no merges or incomplete local main history for the week starting 14 days ago and ending before 7 days ago");
                    }
                }
                let leaks = repo.zip(ctx.scan_terms()).and_then(|(repo, (terms, _))| {
                    let scan = careerbrew_setup::leak_check::scan_repo(repo, false, &terms);
                    (!scan
                        .findings
                        .iter()
                        .any(|(_, finding)| finding == "scan-incomplete"))
                    .then_some(scan.findings.len())
                });
                set(&mut report, "leak_findings", leaks);
                let (tokens, owner) = counters.join().unwrap_or_default();
                set(&mut report, "tokens_per_merge", tokens);
                set(&mut report, "owner_minutes_week", owner);
                if let Some((waiting, red)) = github.join().unwrap_or_default() {
                    set(&mut report, "waiting_changes", waiting);
                    set(&mut report, "main_red", red);
                } else {
                    report["waiting_changes_reason"] = json!(work_measure_changes::NO_ORIGIN);
                    report["main_red_reason"] = json!(work_measure_changes::NO_ORIGIN);
                }
            });
        }
        if let Some(reason) = start_tokens(&ctx.root, since, today, &mut report) {
            report["start_tokens_reason"] = json!(reason);
        }
    }
    let saved = baseline.as_ref().unwrap_or(&Value::Null);
    // Ignore only the incomparable cost. The size check still applies.
    let mut comparable = saved["metrics"].clone();
    if comparable["cost_per_merge"].is_number() && saved["cost_source"] != "agentsview" {
        comparable["cost_per_merge"] = Value::Null;
        report["cost_guard_reason"] = json!("saved cost uses a different or unknown source. Compare the frozen and current dates manually in AgentsView");
    }
    guards(&mut report, &comparable);
    if read_shared && step == Some(12) {
        match careerbrew_teacher::teacher::score_counts(&ctx.root, today) {
            Ok((files, repeated)) => {
                report["score_files"] = json!(files);
                report["taught_twice"] = json!(repeated);
            }
            Err(reason) => {
                for key in ["score_files", "taught_twice"] {
                    report[key] = Value::Null;
                    report[format!("{key}_reason")] = json!(reason);
                }
            }
        }
    }
    if let Some(number @ (3 | 5 | 7 | 12)) = step.filter(|_| read_shared) {
        super::work_measure_success::check(number, &mut report);
    }
    if read_shared && since.is_none() {
        report["cost_per_merge_reason"] = json!("no deployment date. Record the step merge first");
        report["long_chat_percent_reason"] = report["cost_per_merge_reason"].clone();
    }
    report
}

fn daily_read(root: &Path) -> Option<Value> {
    let saved = data::read_json(root, DAILY, json!({})).ok()?;
    for (date, row) in saved.as_object()? {
        date.parse::<NaiveDate>().ok()?;
        if !row.as_object()?.values().all(Value::is_number) {
            return None;
        }
    }
    Some(saved)
}

fn daily(ctx: &Ctx, today: NaiveDate, report: &Value, mut saved: Value) -> Option<()> {
    let rows = saved.as_object_mut()?;
    let metrics: Map<_, _> = report
        .as_object()?
        .iter()
        .filter(|(name, value)| {
            value.is_number()
                && !matches!(
                    name.as_str(),
                    "stops" | "board_time_stops" | "long_silence_minutes"
                )
        })
        .map(|(name, value)| (name.clone(), value.clone()))
        .collect();
    let row = rows
        .entry(today.to_string())
        .or_insert_with(|| json!({}))
        .as_object_mut()?;
    row.extend(metrics);
    if let Some(surface) = report["surface"].as_object() {
        for (key, value) in surface {
            if value.is_number() {
                row.insert(format!("surface_{key}"), value.clone());
            }
        }
    }
    data::write_json(&ctx.root, DAILY, &saved).ok()
}

fn record_start(root: &Path, today: NaiveDate, result: &str) -> Option<()> {
    use chrono::Datelike;
    let result = match result {
        "failed" => 0,
        "opened" => 1,
        "other" => 2,
        _ => return None,
    };
    data::append_jsonl(
        root,
        STARTS,
        &[json!({
            "day": today.num_days_from_ce(), "at": careerbrew_teacher::now_utc(root).timestamp(),
            "result": result,
        })],
    )
    .ok()
}

fn damaged(file: &str) -> Outcome {
    let message = careerbrew_vault::damaged::file_message(
        file,
        "the saved measurements are damaged or unreadable",
        &format!("repair them with careerbrew data edit {file}"),
    );
    outcome(format!("{message}\n"), 2)
}

fn read_saved(root: &Path) -> Result<Option<Value>, Outcome> {
    match root.join(BASELINE).symlink_metadata() {
        Ok(_) => baseline_read(root)
            .map(Some)
            .ok_or_else(|| damaged(BASELINE)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(_) => Err(damaged(BASELINE)),
    }
}

pub fn run(name: &str, args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    if name == "work.start" {
        return super::work_start::run(args, ctx);
    }
    if name == "work.brief" {
        return super::work_brief::run(ctx);
    }
    if name != "work.measure" {
        return None;
    }
    measure(args, ctx, true)
}

// The local screen uses the same report without recording another daily row.
pub(super) fn screen(ctx: &Ctx) -> Option<Outcome> {
    let args = crate::args::parse(ctx.reg, "work.measure", &[])?;
    measure(&args, ctx, false)
}

fn measure(args: &Parsed, ctx: &Ctx, record_daily: bool) -> Option<Outcome> {
    let today = careerbrew_teacher::today(&ctx.root);
    let repo = unowned::repo_root();
    let step = args.int("step");
    let json = args.flag("json");
    let baseline = args.text("save_baseline");
    let merge = args.int("record_merge");
    let start = args.text("record_start");
    let err = || outcome("error: could not record work measurements\n".into(), 2);
    if step.is_some_and(|step| !(0..=13).contains(&step)) {
        return Some(outcome("error: --step takes 0 to 13\n".into(), 2));
    }
    if usize::from(baseline.is_some()) + usize::from(merge.is_some()) + usize::from(start.is_some())
        > 1
    {
        return Some(outcome(
            "error: use one measurement recording option at a time\n".into(),
            2,
        ));
    }
    if let Some(source) = baseline {
        let Ok(_lock) = careerbrew_vault::lock::acquire_parent(&ctx.root.join(BASELINE)) else {
            return Some(damaged(BASELINE));
        };
        let previous = match read_saved(&ctx.root) {
            Ok(value) => value,
            Err(error) => return Some(error),
        };
        let Some((saved, reasons)) =
            save_baseline(ctx, Path::new(source), repo.as_deref(), previous)
        else {
            let message = format!(
                "error: could not save or verify {BASELINE}. Check permissions and inspect it with careerbrew data edit {BASELINE}.\n"
            );
            return Some(outcome(message, 2));
        };
        let mut status = reasons;
        attach_baseline(&mut status, Some(&saved));

        let text = if json {
            format!("{status}\n")
        } else {
            format!(
                "baseline_saved {}\nbaseline_open {}\nunpriced_chats {}\nunpriced_token_percent {}\n{}",
                status["baseline_saved"],
                status["baseline_open"],
                metric_text(&status["baseline"]["metrics"]["unpriced_chats"]),
                metric_text(&status["baseline"]["metrics"]["unpriced_token_percent"]),
                status
                    .as_object()?
                    .iter()
                    .filter_map(|(key, value)| {
                        let name = key.strip_suffix("_reason")?;
                        let reading = if name == "study_days" {
                            metric_text(&saved["metrics"][name])
                        } else {
                            NO_DATA.to_owned()
                        };
                        Some(format!("{name} {reading} ({})\n", value.as_str()?))
                    })
                    .collect::<String>()
            )
        };
        return Some(outcome(text, 0));
    }
    if let Some(merge) = merge {
        if let Err(reason) = record_merge(&ctx.root, repo.as_deref(), merge, today) {
            return Some(outcome(format!("error: {reason}\n"), 2));
        }
        return Some(outcome("work measure: deployed merge recorded\n".into(), 0));
    }
    let baseline = match read_saved(&ctx.root) {
        Ok(value) => value,
        Err(error) => return Some(error),
    };
    // Recording a start holds the directory lock through the local chat scan
    // and daily write. A full report takes it only after collecting the numbers.
    let locked_daily = || {
        let lock = careerbrew_vault::lock::acquire_parent(&ctx.root.join(DAILY)).ok()?;
        Some((lock, daily_read(&ctx.root)?))
    };
    let mut daily_row = None;
    if let Some(start) = start {
        daily_row = locked_daily();
        if daily_row.is_none() {
            return Some(damaged(DAILY));
        }
        if record_start(&ctx.root, today, start).is_none() {
            return Some(err());
        }
    }
    let since = first_day(&ctx.root, step, today);
    let mut report = report(
        ctx,
        repo.as_deref(),
        since,
        today,
        start.is_none(),
        step,
        baseline,
    );
    if step == Some(6) && start.is_none() && !super::work_brief::legacy() {
        super::work_repair::measure(ctx, since, today, &mut report);
    }
    if step == Some(4) && start.is_none() && !super::work_brief::legacy() {
        match handover_days(ctx, since, today) {
            Ok(days) => report["handover_on_board"] = json!(days),
            Err(reason) => report["handover_on_board_reason"] = json!(reason),
        }
    }
    if step == Some(3) && start.is_none() {
        for (field, reason) in [
            ("days", "no recorded work starts"),
            (
                "repeat_answers",
                "no readable lesson or AI engineering skills record",
            ),
            (
                "study_days",
                "no readable lesson or AI engineering skills record",
            ),
            (
                "repeat_right_percent",
                "no subject answered on two different days",
            ),
        ] {
            if report[field] == NO_DATA && report[format!("{field}_reason")].is_null() {
                report[format!("{field}_reason")] = json!(if since.is_none() {
                    "no step 3 deployment date"
                } else {
                    reason
                });
            }
        }
    }
    explain_missing(&mut report, false);
    if record_daily && (start.is_some() || step.is_none()) {
        let Some((_lock, saved)) = daily_row.or_else(locked_daily) else {
            return Some(damaged(DAILY));
        };
        if daily(ctx, today, &report, saved).is_none() {
            return Some(outcome(
                format!("error: could not save {DAILY}. Check write permissions.\n"),
                2,
            ));
        }
    }
    if start.is_some() {
        return Some(outcome("work measure: start recorded\n".into(), 0));
    }
    let text = if json {
        format!("{report}\n")
    } else {
        report
            .as_object()?
            .iter()
            .filter(|(key, _)| key.as_str() != "baseline")
            .map(|(key, value)| {
                if key == "long_chats_not_listed" {
                    return match value.as_u64() {
                        Some(1) => "1 saved chat had no activity in these dates or is gone. It counts as zero.\n".to_owned(),
                        Some(n) if n > 1 => format!("{n} saved chats had no activity in these dates or are gone. They count as zero.\n"),
                        _ => String::new(),
                    };
                }
                format!("{key} {}\n", metric_text(value))
            })
            .collect()
    };
    Some(outcome(text, 0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn busy_main_needs_the_last_page() {
        let today = "2026-12-30".parse().unwrap();
        let pages: Vec<_> = (0..213)
            .collect::<Vec<_>>()
            .chunks(100)
            .map(|ids| {
                let runs: Vec<_> = ids
                    .iter()
                    .map(|i| {
                        json!({
                            "id":i,"head_sha":i.to_string(),"status":"completed",
                            "created_at":"2026-12-27T10:00:00Z",
                            "conclusion": if *i == 201 {"failure"} else {"success"}
                        })
                    })
                    .collect();
                json!({"total_count":213,"workflow_runs":runs})
            })
            .collect();
        assert_eq!(red_pages(&pages, today), Some(1));
        assert_eq!(red_pages(&pages[..2], today), None);
        assert_eq!(
            red_pages(
                &[pages[0].clone(), pages[0].clone(), pages[2].clone()],
                today
            ),
            None
        );
    }

    #[cfg(unix)]
    #[test]
    fn slow_counter_and_a_stalled_process_tree() {
        let shell = Path::new("sh");
        let dir = tempfile::tempdir().unwrap();
        let marker = dir.path().join("late");
        assert_eq!(
            counter_with_timeout(
                shell,
                &[
                    "-c",
                    r#"(touch "$1.started"; sleep 0.5; touch "$1") & wait"#,
                    "sh",
                    marker.to_str().unwrap()
                ],
                Duration::from_millis(250)
            ),
            None
        );
        assert_eq!(
            counter_with_timeout(shell, &["-c", "sleep 0.6; echo 42"], Duration::from_secs(1)),
            Some(json!(42))
        );
        assert!(marker.with_extension("started").exists());
        assert!(!marker.exists());
    }

    #[test]
    fn tooling_numbers_keep_the_latest_complete_shared_values() {
        let today = "2026-08-17".parse().unwrap();
        let tokens = json!([
            {"from":"2026-08-10","through":"2026-08-16","tokensPerPR":4_500_000},
            {"from":"2026-08-03","through":"2026-08-09","tokensPerPR":9_000_000}
        ]);
        let owner = json!({"weeks":[
            {"start":"2026-08-03","complete":true,"owner_minutes":100,"owner_minutes_source":"measured"},
            {"start":"2026-08-10","complete":true,"owner_minutes":120,"owner_minutes_source":"estimate"}
        ]});
        assert_eq!(latest_tokens(&tokens, None, today), Some(4.5));
        assert_eq!(latest_owner(&owner, None, today), Some(120.0));
        let cutoff = Some("2026-08-11".parse().unwrap());
        assert_eq!(latest_tokens(&tokens, cutoff, today), None);
        assert_eq!(latest_owner(&owner, cutoff, today), None);
        let mut missing = owner;
        missing["weeks"][1]["owner_minutes"] = Value::Null;
        assert_eq!(latest_owner(&missing, None, today), None);
    }

    #[test]
    fn runner_guard_rejects_a_twenty_six_percent_increase_and_stale_receipts() {
        let now = "2026-08-17T12:00:00Z".parse().unwrap();
        let reading = r#"{"timestamp":"2026-08-17T08:00:00Z","properties":{"name":"ci_runner_min_per_merge_7d","value":126,"readable":true}}"#;
        let unreadable = r#"{"timestamp":"2026-08-17T10:00:00Z","properties":{"name":"ci_runner_min_per_merge_7d","readable":false}}"#;
        let current = runner_minutes(reading, None, now);
        assert!(runner_change(current, Some(100.0)).is_some_and(|value| value > 25.0));
        assert_eq!(runner_change(Some(125.0), Some(100.0)), Some(25.0));
        assert_eq!(
            runner_minutes(&format!("{reading}\n{unreadable}"), None, now),
            None
        );
        assert_eq!(
            runner_minutes(reading, None, "2026-08-25T12:00:00Z".parse().unwrap()),
            None
        );
    }

    #[test]
    fn cut_delivery_receipt_is_not_a_zero() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("delivered-changes.json");
        std::fs::write(&path, r#"{"complete":true,"merged":0,"changes":["#).unwrap();
        assert!(delivery_receipt(
            None,
            Some(&path),
            FIRST.parse().unwrap(),
            LAST.parse().unwrap()
        )
        .is_none());
    }
}
