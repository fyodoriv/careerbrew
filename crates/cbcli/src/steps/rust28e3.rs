//! Native CLI handler owned by `rust-28e3` (see `steps/mod.rs`):
//! `metrics weekly`, with and without `--dry-run`.
//!
//! Python's `cmd_metrics_weekly` (`src/careerbrew/cli.py`),
//! `metrics_share.collect` and `review.run` (`src/careerbrew/review.py`) are
//! the reference. A run measures the outcome metrics in `config/goals.yaml`
//! from job, tutor, interview, evidence and day data, appends one row to
//! `review.jsonl` (sealed when encryption is on), creates the random
//! machine id in `metrics-share.json` on the first run, and prints the
//! numbers-only payload (or writes it to the metrics folder when sharing is
//! on and `--dry-run` is not given).
//!
//! The handler refuses (exit 64, Python serves the run) when:
//! - a redaction input exists, an installed plugin exists, or the machine
//!   role is `corporate` (plugin resources, policies and readiness rows);
//! - the strategy names dream or target companies (`interview.find_company`
//!   reads the research files), or `tutor/gap-items.yaml` exists;
//! - the data folder holds career-ops data (`score_separation` runs Node);
//! - a value Python reads another way, or where Python raises: a stamp
//!   that is not one of the plain ISO forms below, a naive stamp Python
//!   compares with an aware one, a bool or non-finite number, a row that
//!   is not a map, a missing key Python indexes, a YAML date, a non-ASCII
//!   company name (`strategy.company_key` casefolds it);
//! - `metrics-share.json` exists without a machine id, or a setting
//!   (`metrics_share`, `higher_is_better`) is not a bool;
//! - the clock lands in a daylight-saving gap, or the output folder is in
//!   the data root, or is not a plain absolute path.
use super::Ctx;
use crate::args::Parsed;
use crate::Outcome;
use careerbrew_career::career_ops::company_key;
use careerbrew_reports::review::{
    get, goals, learning, number, or_empty_map, plain_map, py_sum, round, status, str_of, upkeep,
    Clock, Metrics, Num, Pairs, Reader,
};
use careerbrew_reports::stories::{
    done_tasks, plan_files, story_metrics, top_companies, watch_history,
};
use careerbrew_vault::canon::Canon;
use careerbrew_vault::transfer::Context;
use chrono::{Datelike, Duration, NaiveDate};
use std::path::{Path, PathBuf};

/// The route keys this module serves. Each one must be routed `native` in
/// `config/native-routes.txt` and have a parity case in
/// `crates/cbcli/tests/step_rust28e3.rs`.
pub const COMMANDS: &[&str] = &["metrics.weekly"];

/// This module's entry in `super::STEPS`, collected by `build.rs`.
pub const STEP: super::Step = super::Step {
    id: "rust-28e3",
    commands: COMMANDS,
    run,
};

/// Runs one of `COMMANDS`; None refuses (exit 64) and Python runs it.
pub fn run(name: &str, args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    // Redaction inputs are read below (`redaction_terms`): the only
    // redacted line is the closing note, served when no term matches it.
    if !ctx.root.is_absolute() {
        return None;
    }
    match name {
        "metrics.weekly" => weekly(args, ctx),
        _ => None,
    }
}

fn vault_context() -> Option<Context> {
    if std::env::var("HOME").map_or(true, |home| home.is_empty()) {
        return None;
    }
    if let Ok(key) = std::env::var("CAREERBREW_KEY_FILE") {
        if key.starts_with('~') && key != "~" && !key.starts_with("~/") {
            return None;
        }
    }
    Context::from_env().ok()
}

/// The repo whose `config/goals.yaml` and `.metrics/events.jsonl` Python
/// reads (`paths.REPO_ROOT`).
fn repo_root() -> Option<PathBuf> {
    match std::env::var("CAREERBREW_NATIVE_REPO") {
        Ok(repo) if repo.starts_with('/') => Some(PathBuf::from(repo)),
        Ok(_) => None,
        Err(_) => Some(PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))),
    }
}

/// `review.measure(at)`: every metric in measure order, None for no data.
fn measure(r: &Reader, vault: &Context, clock: &Clock, repo: &Path) -> Option<Metrics> {
    let mut out = Metrics::new();
    // `career_ops.score_separation(career_ops.calibrate())` runs Node on
    // career-ops data, so a data folder that holds it goes to Python; with
    // no career-ops folder the value is None (no data).
    if r.path("career-ops").exists() {
        return None;
    }
    out.push(("score_separation", None));
    out.extend(learning(r, clock, repo)?);

    let applications = r.rows(&r.path("jobs/applications.jsonl"))?;
    out.push(("practice_pass_rate", practice_pass_rate(&applications)?));

    out.extend(upkeep(r, clock)?);
    // Company loops are read for the web view; here such a run stays Python's.
    if !top_companies(r)?.is_empty() {
        return None;
    }
    out.extend(story_metrics(r, vault, clock, repo)?);
    Some(out)
}

/// `strategy._interviewed`: a screen or a later stage, or a `rejected` row
/// from the Notion import (issue 835).
fn interviewed(row: &Pairs, stage: &str) -> bool {
    matches!(stage, "screen" | "onsite" | "offer")
        || (stage == "rejected"
            && matches!(get(row, "origin"), Some(Canon::Str(origin)) if origin == "notion"))
}

/// `strategy._sets_tier`: a newer row sets its company's tier when it has
/// one, and a Notion import's `history` row never replaces a tier the owner
/// chose (issue 838).
fn sets_tier(tier: &str, held: &str) -> bool {
    !tier.is_empty() && (tier != "history" || held.is_empty() || held == "history")
}

/// `strategy.pass_rates()["practice"]`, None when no loop. A company
/// rejected or withdrawn before any interview is no loop (issue 835). Rows
/// count in date order, not file order (issue 838), and join by
/// `company_key`, so `Acme` and `acme Inc.` are one company (issue 875).
fn practice_pass_rate(rows: &[Pairs]) -> Option<Option<Num>> {
    let mut dated: Vec<(&str, &Pairs)> = Vec::new();
    for row in rows {
        let at = match get(row, "at") {
            None | Some(Canon::Null) => "",
            Some(Canon::Str(at)) => at.as_str(),
            Some(_) => return None,
        };
        dated.push((at, row));
    }
    dated.sort_by(|a, b| a.0.cmp(b.0)); // stable, like Python's `sorted`
    let mut latest: Vec<(String, String, Vec<String>, bool)> = Vec::new();
    for (_, row) in dated {
        // `strategy.company_key` joins every spelling of a company (issue
        // 875); Python casefolds a non-ASCII name, so that run is refused.
        let company = str_of(row, "company")?;
        if !company.is_ascii() {
            return None;
        }
        let company = company_key(company);
        let stage = str_of(row, "stage")?.to_owned();
        let tier = str_of(row, "tier")?.to_owned();
        let looped = interviewed(row, &stage);
        match latest.iter_mut().find(|(c, _, _, _)| *c == company) {
            Some(slot) => {
                if sets_tier(&tier, &slot.1) {
                    slot.1 = tier;
                }
                slot.2.push(stage);
                slot.3 |= looped;
            }
            None => latest.push((company, tier, vec![stage], looped)),
        }
    }
    let comps: Vec<_> = latest
        .iter()
        .filter(|(_, tier, _, looped)| tier == "practice" && *looped)
        .collect();
    let passed = comps
        .iter()
        .filter(|(_, _, reached, _)| reached.iter().any(|s| s == "onsite" || s == "offer"))
        .count();
    Some((!comps.is_empty()).then(|| Num::Float(round(passed as f64 / comps.len() as f64, 3))))
}

fn sorted_map(mut pairs: Vec<(String, Canon)>) -> Canon {
    pairs.sort_by(|a, b| a.0.cmp(&b.0));
    Canon::Map(pairs.into_iter().map(|(k, v)| (Canon::Str(k), v)).collect())
}

/// `review.run()`: the KEEP share of rows with a value, after appending the
/// review row and emitting `review.run`.
fn review(
    r: &Reader,
    vault: &Context,
    clock: &Clock,
    repo: &Path,
    effects: bool,
) -> Option<Option<Num>> {
    let goals = goals(r, repo)?;
    let values = measure(r, vault, clock, repo)?;
    let mut statuses = Vec::new();
    let mut with_value = 0_i64;
    let mut keep = 0_i64;
    let mut pivots = 0_i64;
    for (name, goal) in &goals {
        let value = values.iter().find(|(n, _)| n == name).and_then(|(_, v)| *v);
        let st = status(value, goal)?;
        if value.is_some() {
            with_value += 1;
            keep += i64::from(st == "KEEP");
        }
        pivots += i64::from(st == "PIVOT");
        statuses.push((name.clone(), Canon::Str(st.into())));
    }
    let row = sorted_map(vec![
        (
            "at".into(),
            Canon::Str(clock.at.format("%Y-%m-%dT%H:%M:%S%:z").to_string()),
        ),
        (
            "values".into(),
            sorted_map(
                values
                    .iter()
                    .map(|(n, v)| ((*n).to_owned(), v.map_or(Canon::Null, Num::canon)))
                    .collect(),
            ),
        ),
        ("status".into(), sorted_map(statuses)),
    ]);
    if effects {
        r.store.append_jsonl(&r.path("review.jsonl"), &[row]).ok()?;
        careerbrew_tutor::emit(
            &r.root,
            "review.run",
            vec![
                ("status", Canon::Str("ok".into())),
                ("pivots", Canon::Int(pivots.into())),
            ],
        )
        .ok()?;
    }
    Some((with_value > 0).then(|| Num::Float(round(keep as f64 / with_value as f64, 3))))
}

/// `metrics_share._machine_id()`: Python makes 16 random hex digits.
/// Without effects a missing id reads as a placeholder and nothing is
/// written.
fn machine_id(r: &Reader, effects: bool) -> Option<String> {
    let path = r.path("metrics-share.json");
    if !path.exists() {
        if !effects {
            return Some(String::new());
        }
        let id = careerbrew_day::token_hex16().ok()?[..16].to_owned();
        let data = Canon::Map(vec![(
            Canon::Str("machine_id".into()),
            Canon::Str(id.clone()),
        )]);
        r.store.write_json(&path, &data).ok()?;
        return Some(id);
    }
    let data = or_empty_map(r.json(&path, Canon::Map(Vec::new()))?)?;
    match get(&data, "machine_id") {
        Some(Canon::Str(id)) if !id.is_empty() && id.chars().all(|c| (' '..='~').contains(&c)) => {
            Some(id.clone())
        }
        _ => None,
    }
}

/// `metrics_share.collect()` for this week; the metrics in key order.
/// Without effects it only checks that every input is served: no row, no
/// event, no machine id is written, so a refusal leaves nothing behind.
fn collect(
    r: &Reader,
    vault: &Context,
    clock: &Clock,
    repo: &Path,
    effects: bool,
) -> Option<(String, Vec<(&'static str, Num)>)> {
    let day = clock.date();
    let start = day - Duration::days(i64::from(day.weekday().num_days_from_monday()));
    let end = start + Duration::days(7);
    let in_week = |text: &str| -> Option<Option<NaiveDate>> {
        Some(
            clock
                .local_day(text)
                .ok()?
                .filter(|d| start <= *d && *d < end),
        )
    };
    let stamp = |row: &Pairs, key: &str| -> Option<String> {
        match get(row, key) {
            None => Some(String::new()),
            Some(Canon::Str(text)) => Some(text.clone()),
            Some(_) => None,
        }
    };
    let mut m: Vec<(&'static str, Num)> = Vec::new();
    let mut days: Vec<NaiveDate> = Vec::new();
    for row in r.rows(&r.path("logs/events.jsonl"))? {
        if let Some(d) = in_week(&stamp(&row, "ts")?)? {
            if !days.contains(&d) {
                days.push(d);
            }
        }
    }
    m.push(("sessions", Num::Int(days.len() as i64)));
    if let Some(share) = review(r, vault, clock, repo, effects)? {
        m.push(("keep_share", share));
    }
    let mut coverage = None;
    for row in r.rows(&r.path("metrics.jsonl"))? {
        if matches!(get(&row, "metric"), Some(Canon::Str(m)) if m == "promo_coverage") {
            if let Some(value) = get(&row, "value") {
                if let Some(n) = number(value).ok()? {
                    coverage = Some(n.f());
                }
            }
        }
    }
    if let Some(value) = coverage {
        m.push(("promo_coverage", Num::Float(value)));
    }
    let mut items = 0_i64;
    for row in r.rows(&r.path("work/evidence.jsonl"))? {
        items += i64::from(in_week(&stamp(&row, "at")?)?.is_some());
    }
    m.push(("evidence_items", Num::Int(items)));
    let (lo, hi) = (start.to_string(), end.to_string());
    let plans: Vec<_> = plan_files(r)?
        .into_iter()
        .filter(|(stem, _)| lo <= *stem && *stem < hi)
        .collect();
    m.push(("day_plans", Num::Int(plans.len() as i64)));
    let mut planned: Vec<String> = Vec::new();
    for (_, path) in &plans {
        let data = or_empty_map(r.json(path, Canon::Map(Vec::new()))?)?;
        let schedule = match get(&data, "schedule") {
            None => Vec::new(),
            Some(Canon::List(items)) => items.clone(),
            Some(_) => return None,
        };
        for item in &schedule {
            let task = str_of(plain_map(item)?, "task")?;
            if !(task.starts_with("goal:") || task.starts_with("gate:"))
                && !planned.iter().any(|p| p == task)
            {
                planned.push(task.to_owned());
            }
        }
    }
    if !planned.is_empty() {
        let done = done_tasks(r, clock)?;
        let hits = planned
            .iter()
            .filter(|p| done.iter().any(|(id, _)| id == *p))
            .count();
        m.push((
            "planned_done_share",
            Num::Float(round(hits as f64 / planned.len() as f64, 3)),
        ));
    }
    let mut cpu: Vec<f64> = watch_history(r)?.iter().map(|n| n.f()).collect();
    if !cpu.is_empty() {
        cpu.sort_by(f64::total_cmp);
        let index = ((0.95 * cpu.len() as f64).ceil() as usize).max(1) - 1;
        m.push(("watcher_cpu_p95_ms", Num::Float(cpu[index])));
    }
    let gate = repo.join(".metrics/events.jsonl");
    let mut seconds = Vec::new();
    let mut runs = 0_i64;
    for row in r.rows(&gate)? {
        if !matches!(get(&row, "event"), Some(Canon::Str(e)) if e == "check.step") {
            continue;
        }
        let Some(value) = get(&row, "seconds") else {
            continue;
        };
        let Some(n) = number(value).ok()? else {
            continue;
        };
        if in_week(&stamp(&row, "ts")?)?.is_some() {
            seconds.push(Num::Float(n.f()));
            runs += i64::from(matches!(get(&row, "name"), Some(Canon::Str(n)) if n == "docs"));
        }
    }
    if runs > 0 {
        m.push((
            "gate_seconds_avg",
            Num::Float(round(py_sum(&seconds).f() / runs as f64, 1)),
        ));
    }
    if effects {
        // Python's `paths.sub` makes each folder it names.
        for folder in ["day", "prep", "tutor", "work"] {
            std::fs::create_dir_all(r.path(folder)).ok()?;
        }
    }
    let id = machine_id(r, effects)?;
    m.sort_by(|a, b| a.0.cmp(b.0));
    Some((id, m))
}

/// `json.dumps(payload, indent=1, sort_keys=True)`.
fn payload_text(id: &str, week: &str, metrics: &[(&str, Num)]) -> String {
    let mut out = format!("{{\n \"machine_id\": \"{id}\",\n \"metrics\": {{\n");
    let lines: Vec<String> = metrics
        .iter()
        .map(|(k, v)| format!("  \"{k}\": {}", v.text()))
        .collect();
    out.push_str(&lines.join(",\n"));
    out.push_str(&format!(
        "\n }},\n \"tool\": \"careerbrew\",\n \"version\": \"{}\",\n \"week\": \"{week}\"\n}}",
        crate::events::version()
    ));
    out
}

/// `metrics_share.out_dir()`, None for a form Python may spell otherwise.
fn out_dir() -> Option<String> {
    let dir = match std::env::var("CAREERBREW_METRICS_DIR") {
        Ok(dir) if !dir.is_empty() => {
            if let Some(rest) = dir.strip_prefix("~/") {
                format!("{}/{rest}", std::env::var("HOME").ok()?)
            } else if dir.starts_with('~') {
                return None;
            } else {
                dir
            }
        }
        _ => format!(
            "{}/.local/share/careerbrew/metrics",
            std::env::var("HOME").ok()?
        ),
    };
    let plain = dir.starts_with('/')
        && dir.len() > 1
        && !(dir.contains("//")
            || dir.contains("/./")
            || dir.ends_with("/.")
            || dir.contains("/../")
            || dir.ends_with("/..")
            || dir.ends_with('/'))
        && dir.chars().all(|c| (' '..='~').contains(&c));
    plain.then_some(dir)
}

fn weekly(args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    let vault = vault_context()?;
    let repo = repo_root()?;
    if !careerbrew_setup::plugins::installed().ok()?.is_empty()
        || careerbrew_setup::machine::role().ok()? == "corporate"
    {
        return None;
    }
    let settings = or_empty_map(
        vault
            .store()
            .read_yaml(
                &ctx.root.join("settings.yaml"),
                Canon::Map(Vec::new()),
                true,
            )
            .ok()?,
    )?;
    let on = match get(&settings, "metrics_share") {
        None => false,
        Some(Canon::Bool(b)) => *b,
        Some(_) => return None,
    };
    let clock = Clock::now(&ctx.root)?;
    let day = clock.date();
    let week = format!("{}-W{:02}", day.iso_week().year(), day.iso_week().week());
    let dry = args.flag("dry_run");
    let target = if dry || !on {
        None
    } else {
        let dir = out_dir()?;
        let root = ctx.root.to_str()?;
        let resolved = std::fs::canonicalize(&ctx.root).ok()?;
        let resolved = resolved.to_str()?;
        let inside = |p: &str| p == root || p.starts_with(&format!("{root}/"));
        let inside_resolved = |p: &str| p == resolved || p.starts_with(&format!("{resolved}/"));
        if inside(&dir) || inside_resolved(&dir) {
            return None;
        }
        if let Ok(real) = std::fs::canonicalize(&dir) {
            if inside_resolved(real.to_str()?) {
                return None;
            }
        }
        Some(dir)
    };
    let name = format!("weekly-{week}.json");
    // The one `say` line goes through `privacy.redact`: served only when
    // no sensitive term matches it.
    let note = match &target {
        Some(dir) => format!("wrote {dir}/{name}"),
        None if on => "dry run: nothing written".to_owned(),
        None => "metrics sharing is off (opt in: careerbrew config set metrics_share true); nothing written".to_owned(),
    };
    let terms = careerbrew_feed::sources::redaction_terms(&ctx.root).ok()?;
    if careerbrew_policy::redact(&note, &terms) != note {
        return None;
    }
    let reader = Reader {
        store: vault.store(),
        root: ctx.root.clone(),
    };
    // A check pass first: a refusal must come before any write.
    collect(&reader, &vault, &clock, &repo, false)?;
    let (id, metrics) = collect(&reader, &vault, &clock, &repo, true)?;
    let text = payload_text(&id, &week, &metrics);
    let stdout = match target {
        None => format!("{text}\n{note}\n"),
        Some(dir) => {
            // `write()` collects again: a second review row and event.
            let (id, metrics) = collect(&reader, &vault, &clock, &repo, true)?;
            let text = payload_text(&id, &week, &metrics);
            std::fs::create_dir_all(&dir).ok()?;
            let parent = std::fs::canonicalize(&dir).ok()?;
            let temporary = parent.join(format!(".metrics-native-{}.tmp", std::process::id()));
            std::fs::write(&temporary, format!("{text}\n")).ok()?;
            if std::fs::rename(&temporary, parent.join(&name)).is_err() {
                let _ = std::fs::remove_file(&temporary);
                return None;
            }
            careerbrew_tutor::emit(
                &ctx.root,
                "metrics.weekly",
                vec![
                    ("status", Canon::Str("ok".into())),
                    ("items", Canon::Int((metrics.len() as i64).into())),
                ],
            )
            .ok()?;
            format!("{note}\n")
        }
    };
    Some(Outcome {
        stdout,
        stderr: String::new(),
        code: 0,
        emit_event: true,
    })
}
