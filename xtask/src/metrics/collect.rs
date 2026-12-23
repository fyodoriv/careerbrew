//! One collection owns the measurement inputs. Keep command output out of the report.
use chrono::{DateTime, Local};
use regex::Regex;
use serde_json::{json, Value};
use std::{collections::BTreeMap, env, fs, io, path::Path, process::Command};

pub(super) const CLAIMS: &[(&str, &[&str])] = &[
    (
        "jobs",
        &["us-04-strategy", "us-48-job-choice", "us-126-career-ops"],
    ),
    (
        "interviews",
        &[
            "us-05-drill",
            "us-06-progress-chart",
            "us-17-interview",
            "us-18-prep",
            "us-39-flashcards",
            "us-45-teacher",
            "us-46-exercises",
            "us-57-voice-practice",
        ],
    ),
    (
        "promotion",
        &[
            "us-07-evidence",
            "us-09-promo",
            "us-16-linkedin",
            "us-28-ladder-import",
        ],
    ),
    (
        "workday",
        &[
            "us-23-day-watch",
            "us-25-day-plan",
            "us-52-daily-log",
            "us-59-pm-update",
            "us-61-work-feed",
            "us-63-today-open-asks",
            "us-82-active-now",
        ],
    ),
    ("standup", &["us-65-standup-report"]),
    (
        "learning",
        &[
            "us-56-project-explain",
            "us-80-learn-project",
            "us-83-learn-replay-tour",
        ],
    ),
    (
        "privacy",
        &["us-08-backup", "us-13-privacy", "us-43-encryption-at-rest"],
    ),
    (
        "platform",
        &[
            "us-53-actions-and-slack",
            "us-67-run-pages",
            "us-62-notifications",
            "us-72-every-control",
            "us-84-decision-signals",
        ],
    ),
];

const FIELD_CMD: &str = "careerbrew metrics field --json";
const RESULTS: &str = ".metrics/e2e-results.json";
const REPORT: &str = "docs/proof/metrics.json";

fn run(program: &str, args: &[&str]) -> io::Result<String> {
    capture(Command::new(program).args(args))
}

fn capture(command: &mut Command) -> io::Result<String> {
    let output = command.output()?;
    // A command that failed gives no number, whatever it printed.
    if !output.status.success() {
        return Ok(String::new());
    }
    let mut text = String::from_utf8_lossy(&output.stdout).into_owned();
    text.push_str(&String::from_utf8_lossy(&output.stderr));
    Ok(text)
}

fn metric(value: Value, unit: &str, kind: &str, command: &str) -> Value {
    json!({"value":value,"unit":unit,"kind":kind,"command":command})
}

/// Where the numbers came from: a named hosted run, or this computer (a private copy).
fn source(day: &str, machine: &str, hosted: Option<&str>) -> String {
    match hosted {
        Some(id) => format!("hosted CI run {id}, {day}, {machine}"),
        None => format!("local run, {day}, {machine}"),
    }
}

fn stories(metrics: &mut Value, machine: &str, hosted: Option<&str>) -> io::Result<()> {
    let file = Path::new(RESULTS);
    if !file.is_file() {
        return Err(io::Error::other(format!(
            "no story results in {RESULTS} (fix: a green scripts/e2e.sh)"
        )));
    }
    let stamp = DateTime::<Local>::from(file.metadata()?.modified()?);
    let day = stamp.date_naive().to_string();
    let saved: Value = serde_json::from_slice(&fs::read(file)?)?;
    let results = saved["results"]
        .as_object()
        .ok_or_else(|| io::Error::other("missing story results"))?;
    let kind = format!("{}, last `scripts/e2e.sh`", source(&day, machine, hosted));
    let passed = |key: &str| results.get(key).is_some_and(|v| v == "ok");
    for &(name, stories) in CLAIMS {
        let ok = stories
            .iter()
            .filter(|s| passed(&format!("tests/e2e/{s}.sh")))
            .count();
        metrics[format!("stories_{name}")] = metric(
            json!(format!("{ok}/{}", stories.len())),
            "e2e stories pass",
            &kind,
            "scripts/e2e.sh (results in .metrics/e2e-results.json)",
        );
    }
    let text = fs::read_to_string("docs/metrics.md")?;
    let rows = Regex::new(r"(?m)^\| \d+ \|.*?(tests/e2e/us-[\w.-]+\.sh)").unwrap();
    let (mut ok, mut total) = (0, 0);
    for row in rows.captures_iter(&text) {
        total += 1;
        ok += i32::from(passed(&row[1]));
    }
    metrics["capability_coverage"] = metric(
        json!(format!("{ok}/{total}")),
        "capabilities with a passing e2e test",
        &kind,
        "scripts/e2e.sh results for the docs/metrics.md rows",
    );
    let good = results.values().filter(|v| *v == "ok").count();
    metrics["e2e_stories"] = metric(
        json!(format!("{good}/{}", results.len())),
        "e2e story files pass",
        &kind,
        "scripts/e2e.sh",
    );
    Ok(())
}

fn checks(metrics: &mut Value, kind: &str) -> io::Result<()> {
    let unit = run(
        "uv",
        &[
            "run",
            "--quiet",
            "python",
            "-m",
            "pytest",
            "--collect-only",
            "-q",
            "-p",
            "no:xdist",
            "tests/unit",
        ],
    )?;
    let count = Regex::new(r"(\d+) tests? collected")
        .unwrap()
        .captures(&unit)
        .and_then(|c| c[1].parse::<u64>().ok());
    metrics["unit_tests"] = metric(
        json!(count),
        "unit tests",
        kind,
        "uv run pytest --collect-only -q tests/unit",
    );
    let cases = run("evals/run.sh", &[])?;
    if let Some(c) = Regex::new(r"(\d+) CLI cases run, \d+ LLM-judged cases listed, (\d+) failure")
        .unwrap()
        .captures(&cases)
    {
        let total: i64 = c[1].parse().map_err(io::Error::other)?;
        let failures: i64 = c[2].parse().map_err(io::Error::other)?;
        metrics["eval_cases"] = metric(
            json!(format!("{}/{total}", total - failures)),
            "deterministic eval cases pass",
            kind,
            "evals/run.sh",
        );
    }
    // `agreement` needs a data folder. An empty one keeps the owner's data out of it.
    let home = tempfile::tempdir()?;
    let agreement = capture(
        Command::new("evals/run.sh")
            .arg("agreement")
            .env("CAREERBREW_HOME", home.path()),
    )?;
    let fraction = Regex::new(r"(\d+/\d+) labels")
        .unwrap()
        .captures(&agreement)
        .map(|c| c[1].to_owned());
    metrics["judge_labels"] = metric(
        json!(fraction),
        "LLM-judged cases with an owner label",
        kind,
        "evals/run.sh agreement",
    );
    Ok(())
}

fn field(
    metrics: &mut Value,
    old: &serde_json::Map<String, Value>,
    today: &str,
    machine: &str,
) -> io::Result<()> {
    let raw = run(
        "uv",
        &[
            "run",
            "--quiet",
            "python",
            "-m",
            "careerbrew",
            "metrics",
            "field",
            "--json",
        ],
    )?;
    let since = old
        .get("field_recording_since")
        .and_then(|m| m["value"].as_str())
        .filter(|x| !x.is_empty())
        .unwrap_or(today);
    metrics["field_recording_since"] = metric(
        json!(since),
        "date field recording turned on",
        &format!("real use, {machine}"),
        FIELD_CMD,
    );
    let Some(data) = raw
        .find('{')
        .and_then(|i| serde_json::from_str::<Value>(&raw[i..]).ok())
    else {
        return Ok(());
    };
    let start = data
        .get("since")
        .ok_or_else(|| io::Error::other("missing field start date"))?;
    let kind = format!(
        "real use, local aggregate, n=1 machine, since {}",
        super::scalar(start)
    );
    let count = |key: &str| {
        data[key]
            .as_u64()
            .ok_or_else(|| io::Error::other("missing field count"))
    };
    let runs = count("runs")?;
    let actions = count("action_runs")?;
    let failed = count("runs_failed")?;
    let measured = count("measured_baselines")?;
    let baselines = count("baselines")?;
    let entry = |value, unit: &str| metric(value, unit, &kind, FIELD_CMD);
    metrics["field_machine"] = entry(json!("one machine"), "machines measured");
    metrics["field_machine"]["since"] = json!(start);
    metrics["field_time_saved"]=entry(json!((actions>0).then_some(&data["minutes_saved"])),&format!("min saved over {actions} action run(s); baselines {measured}/{baselines} timed by hand, the rest estimates"));
    metrics["field_time_saved"]["by_week"] = data["minutes_saved_by_week"].clone();
    metrics["field_success_rate"] = entry(
        json!((runs > 0).then_some(&data["success_rate"])),
        &format!("% of {runs} real runs ended ok"),
    );
    metrics["field_actions_done"]=entry(json!((actions>0).then_some(actions)),"manual-work actions careerbrew did (PM update, standup, day log, day plan, evidence, promotion doc, job scan)");
    let rate = (runs > 0).then(|| {
        format!("{:.3}", failed as f64 / runs as f64)
            .parse::<f64>()
            .unwrap()
    });
    metrics["field_errors_per_run"] = entry(
        json!(rate),
        &format!("errors per real run ({failed} of {runs})"),
    );
    Ok(())
}

fn events(metrics: &mut Value, machine: &str, hosted: Option<&str>) -> io::Result<()> {
    let extra = env::var_os("PROOF_EVENTS").unwrap_or_default();
    let mut days = BTreeMap::<String, (usize, usize)>::new();
    let (mut seconds, mut runs) = (0.0, 0usize);
    for file in std::iter::once(".metrics/events.jsonl".into()).chain(env::split_paths(&extra)) {
        if !file.is_file() {
            continue;
        }
        for line in fs::read_to_string(file)?.lines() {
            let Ok(row) = serde_json::from_str::<Value>(line) else {
                continue;
            };
            if row["event"] != "check.step" {
                continue;
            }
            let day = row["ts"]
                .as_str()
                .and_then(|s| s.get(..10))
                .ok_or_else(|| io::Error::other("invalid gate date"))?;
            let (good, total) = days.entry(day.to_owned()).or_default();
            *total += 1;
            if row["ok"] == true {
                *good += 1;
                if row["name"] == "e2e" {
                    seconds += super::scalar(&row["seconds"])
                        .parse::<f64>()
                        .map_err(io::Error::other)?;
                    runs += 1;
                }
            }
        }
    }
    if days.is_empty() {
        return Ok(());
    }
    let (first, last) = (
        days.keys().next().unwrap(),
        days.keys().next_back().unwrap(),
    );
    let span = match hosted {
        Some(_) => source(last, machine, hosted),
        None => format!("local runs, {first} to {last}, {machine}"),
    };
    let percent = |good: usize, total: usize| {
        format!("{:.1}", 100.0 * good as f64 / total as f64)
            .parse::<f64>()
            .unwrap()
    };
    let (good, total) = days.values().fold((0, 0), |(a, b), (x, y)| (a + x, b + y));
    let daily = days
        .into_iter()
        .map(|(day, (x, y))| (day, percent(x, y)))
        .collect::<BTreeMap<_, _>>();
    let mut rate = metric(
        json!(percent(good, total)),
        "% of gate steps passed",
        &span,
        "scripts/check.sh (steps in .metrics/events.jsonl)",
    );
    rate["runs"] = json!(total);
    rate["by_day"] = json!(daily);
    // One hosted run holds no multi-day record, so it gives no pass rate (issue #310).
    if hosted.is_none() {
        metrics["gate_step_pass_rate"] = rate;
    }
    if runs > 0 {
        metrics["e2e_seconds"] = metric(
            json!((seconds / runs as f64).round_ties_even() as i64),
            "s, mean green e2e step",
            &span,
            "mean green `e2e` step in .metrics/events.jsonl",
        );
        metrics["e2e_seconds"]["runs"] = json!(runs);
    }
    Ok(())
}

pub(super) fn collect() -> io::Result<bool> {
    let today = Local::now().date_naive().to_string();
    let system = run("uname", &["-s"])?;
    let system = match system.trim() {
        "Darwin" => "macOS",
        other => other,
    };
    let machine = format!("{system} {}", run("uname", &["-m"])?.trim());
    let report = Path::new(REPORT);
    let old = if report.is_file() {
        serde_json::from_slice::<Value>(&fs::read(report)?)?
    } else {
        json!({"metrics":{}})
    };
    let old = old["metrics"]
        .as_object()
        .ok_or_else(|| io::Error::other("missing metrics"))?;
    let run_id = env::var("GITHUB_RUN_ID").ok().filter(|v| !v.is_empty());
    let hosted = run_id.as_deref();
    let kind = source(&today, &machine, hosted);
    let mut metrics = json!({});
    stories(&mut metrics, &machine, hosted)?;
    checks(&mut metrics, &kind)?;
    if env::var_os("PROOF_FIELD").is_some_and(|v| v == "1") {
        field(&mut metrics, old, &today, &machine)?;
    }
    let scan = run("scripts/leak-check.sh", &[])?;
    if let Some(c) = Regex::new(r"privacy scan: (\d+) file\(s\), (\d+) finding")
        .unwrap()
        .captures(&scan)
    {
        let findings: u64 = c[2].parse().map_err(io::Error::other)?;
        metrics["leak_findings"] = metric(
            json!(findings),
            &format!(
                "findings by the leak-check patterns in {} tracked files",
                &c[1]
            ),
            &kind,
            "scripts/leak-check.sh",
        );
    }
    events(&mut metrics, &machine, hosted)?;
    // A hosted report never carries a gap: a missing input fails the run.
    if hosted.is_some() {
        for name in [
            "unit_tests",
            "eval_cases",
            "judge_labels",
            "leak_findings",
            "e2e_seconds",
        ] {
            if metrics[name]["value"].is_null() {
                return Err(io::Error::other(format!("no input for {name}")));
            }
        }
    }
    for (name, row) in metrics.as_object_mut().unwrap() {
        let mut history = old
            .get(name)
            .and_then(|m| m["history"].as_array())
            .cloned()
            .unwrap_or_default();
        history.retain(|h| h["date"] != today);
        history.push(json!({"date":today,"value":row["value"]}));
        row["history"] = json!(history);
        row["date"] = json!(today);
    }
    fs::create_dir_all(report.parent().unwrap())?;
    let text = serde_json::to_string_pretty(&json!({"metrics":metrics}))?;
    fs::write(report, format!("{text}\n"))?;
    Ok(true)
}
