//! Timing table and README proof collection, rendering and validation.
mod collect;
use serde_json::Value;
use std::{
    collections::BTreeMap,
    ffi::OsString,
    fs,
    io::{self, BufRead},
    path::Path,
    process::ExitCode,
};
const START: &str = "<!-- proof:start -->";
const END: &str = "<!-- proof:end -->";
const PUBLISHED:&str="Headline rows are field data from careerbrew's own content-free event log. `careerbrew metrics field` builds one machine's totals; `scripts/metrics.sh proof` copies the totals, never the machine label, into `docs/proof/metrics.json` and rewrites this section.\n\nMachines so far: one. Source: the local aggregate, n=1 machine. More machines are `not measured yet`: sending totals to PostHog through one telemetry adapter comes in a later PR; today nothing is sent from a machine.";
const LOCAL:&str="Headline rows are field data: each machine measures its own real use in its own content-free event log, and `careerbrew metrics field` shows that machine's totals.\n\nThis repository holds no machine's totals, so the Result column points you to your own. `PROOF_FIELD=1 scripts/metrics.sh proof` copies your totals, never a machine label, into your copy of `docs/proof/metrics.json`; nothing is sent from a machine.";
const OUTCOMES:&str="| Outcomes in real use (offers, promotion coverage, readiness) | Goal-Question-Metric (Basili, Caldiera & Rombach 1994) | `careerbrew review` over 4 weeks | not measured yet (task `proof-real-use-outcomes`) | — |";
const ROWS:&[(&str,&str,&str)]=&[
("field_time_saved","It saves you time (headline)","Time saved = your manual minutes minus your time in careerbrew, per action (Goal-Question-Metric, Basili, Caldiera & Rombach 1994). In the web app it is your own time from the open to Copy, Send, or Accept; a CLI run counts only its run time, an upper bound. An untimed baseline is an estimate."),
("field_actions_done","It does the manual work for you","Each run of a manual-work action is work you did not do by hand."),
("field_success_rate","Real runs work","Share of real CLI runs that ended ok."),
("field_errors_per_run","Few errors in real use","Errors are counted by class only; a broken story is fixed first (AGENTS.md rule 8)."),
];

fn scalar(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        Value::Null => "None".to_owned(),
        Value::Bool(b) => if *b { "True" } else { "False" }.into(),
        other => other.to_string(),
    }
}

fn chart(title: &str, unit: &str, points: &serde_json::Map<String, Value>, daily: bool) -> String {
    let labels = points
        .keys()
        .map(|s| {
            format!(
                "\"{}\"",
                if daily {
                    s.get(5..).unwrap_or_default()
                } else {
                    s
                }
            )
        })
        .collect::<Vec<_>>()
        .join(", ");
    let values = points.values().map(scalar).collect::<Vec<_>>().join(", ");
    format!("\n\n```mermaid\nxychart-beta\n  title \"{title}\"\n  x-axis [{labels}]\n  y-axis {unit}\n  bar [{values}]\n```")
}

fn section(m: &Value) -> String {
    let published = m.get("field_recording_since").is_some();
    let since = m["field_recording_since"]["value"]
        .as_str()
        .unwrap_or("today");
    let intro = if published { PUBLISHED } else { LOCAL };
    let mut text = format!(
        "{START}\n{intro}\n\n| Claim | Theory | Metric | Result | Source |\n|---|---|---|---|---|"
    );
    let val = |name: &str| {
        let v = &m[name];
        if v["value"].is_null() {
            "not measured yet".to_owned()
        } else {
            format!("{} {}", scalar(&v["value"]), scalar(&v["unit"]))
        }
    };
    for &(name, claim, theory) in ROWS {
        let (result, source) = if !published {
            (
                "your own number: run `careerbrew metrics field`".into(),
                "—".into(),
            )
        } else if m[name]["value"].is_null() {
            (
                format!("not measured yet (field recording on since {since})"),
                "—".into(),
            )
        } else {
            (
                val(name),
                format!("`docs/proof/metrics.json` ({})", scalar(&m[name]["kind"])),
            )
        };
        text.push_str(&format!(
            "\n| {claim} | {theory} | `careerbrew metrics field` | {result} | {source} |"
        ));
    }
    text.push_str(&format!("\n{OUTCOMES}\n\n"));
    let saved = &m["field_time_saved"];
    if let Some(points) = saved["by_week"]
        .as_object()
        .filter(|v| !v.is_empty() && !saved["value"].is_null())
    {
        text.push_str(&format!(
            "Minutes saved per week ({}):",
            scalar(&saved["kind"])
        ));
        text.push_str(&chart(
            "Minutes saved per week",
            "\"minutes\"",
            points,
            false,
        ));
    } else if published {
        text.push_str(&format!("Minutes saved per week: no chart yet. Field recording is on since {since}; the chart appears after the first real week."));
    } else {
        text.push_str(
            "Minutes saved per week: `careerbrew metrics time-saved` shows your own chart data.",
        );
    }
    let stories = collect::CLAIMS
        .iter()
        .map(|(k, _)| {
            let v = m[format!("stories_{k}")]
                .get("value")
                .map(scalar)
                .unwrap_or_else(|| "?".into());
            format!("{k} {v}")
        })
        .collect::<Vec<_>>()
        .join(", ");
    let kind = m["e2e_stories"]["kind"].as_str().unwrap_or("local run");
    text.push_str(&format!("\n\n**Engineering health** (tests, not proof of value; {kind}, synthetic data):\n\n- E2E stories per use case: {stories}."));
    text.push_str(&format!(
        "\n- All stories: {}. Capabilities: {}.",
        val("e2e_stories"),
        val("capability_coverage")
    ));
    // A hosted run counts no unit tests. A kept local count names where it is from.
    let mut units = val("unit_tests");
    let from = m["unit_tests"]["kind"].as_str().unwrap_or_default();
    if kind.starts_with("hosted CI run ") && from.starts_with("local run") {
        units = format!("{units} ({from})");
    }
    text.push_str(&format!(
        "\n- Unit tests: {}. Evals: {}. Judge labels: {}.",
        units,
        val("eval_cases"),
        val("judge_labels")
    ));
    text.push_str(&format!(
        "\n- Leak scan: {}. E2E step time: {}.",
        val("leak_findings"),
        val("e2e_seconds")
    ));
    let gate = &m["gate_step_pass_rate"];
    if let Some(days) = gate["by_day"].as_object().filter(|d| !d.is_empty()) {
        text.push_str(&format!(
            "\n- Gate steps passed: {} ({}).",
            val("gate_step_pass_rate"),
            scalar(&gate["kind"])
        ));
        text.push_str(&chart(
            "Gate steps passed, days with runs (%)",
            "\"%\" 0 --> 100",
            days,
            true,
        ));
    }
    format!("{text}\n{END}")
}

fn proof(render: bool) -> io::Result<bool> {
    let data: Value = serde_json::from_slice(&fs::read("docs/proof/metrics.json")?)?;
    let metrics = &data["metrics"];
    let map = metrics
        .as_object()
        .ok_or_else(|| io::Error::other("missing metrics"))?;
    let text = fs::read_to_string("README.md")?;
    let range = text
        .find(START)
        .and_then(|at| text[at..].find(END).map(|end| at..at + end + END.len()));
    if render {
        if let Some(span) = range {
            let mut updated = text;
            updated.replace_range(span, &section(metrics));
            fs::write("README.md", updated)?;
        }
        return Ok(true);
    }
    let mut issues = vec![];
    for (name, entry) in map {
        for key in ["value", "unit", "date", "kind", "command"] {
            if (entry[key].is_null() || entry[key] == "")
                && !(key == "value" && name.starts_with("field_"))
            {
                issues.push(format!("{name}: no {key}"));
            }
        }
    }
    match range {
        None => issues.push("README.md: no proof section markers".into()),
        Some(span) if text[span.clone()] != section(metrics) => issues
            .push("README.md: the Proof section differs from `cargo xtask proof render`".into()),
        _ => {}
    }
    for issue in &issues {
        println!("proof: {issue}");
    }
    println!("proof: {} problem(s)", issues.len());
    Ok(issues.is_empty())
}

#[derive(Default)]
struct Totals {
    runs: usize,
    seconds: f64,
    max: f64,
    fails: usize,
}

fn timings() -> io::Result<bool> {
    // The number to watch until Python is gone (issue #1392).
    println!(
        "product python lines (*.py outside tests/): {}",
        crate::python_growth::product_lines(Path::new(".")).unwrap_or(0)
    );
    let mut files = vec![];
    if Path::new(".metrics").is_dir() {
        for item in fs::read_dir(".metrics")? {
            let path = item?.path();
            if path.extension().is_some_and(|s| s == "jsonl")
                && !path
                    .file_name()
                    .unwrap()
                    .as_encoded_bytes()
                    .starts_with(b".")
            {
                files.push(path);
            }
        }
    }
    if files.is_empty() {
        println!("metrics: no data yet; run scripts/check.sh");
        return Ok(true);
    }
    files.sort();
    let mut totals = BTreeMap::<String, Totals>::new();
    for file in files {
        for line in io::BufReader::new(fs::File::open(file)?).lines() {
            let Ok(row) = serde_json::from_str::<Value>(&line?) else {
                continue;
            };
            let Some(name) = row["name"].as_str().filter(|n| !n.is_empty()) else {
                continue;
            };
            let secs = row["seconds"].as_f64().unwrap_or_default();
            let t = totals.entry(name.to_owned()).or_default();
            t.runs += 1;
            t.fails += usize::from(row["ok"] != true);
            t.seconds += secs;
            t.max = t.max.max(secs);
        }
    }
    println!(
        "{:<14} {:>6} {:>8} {:>8} {:>6}",
        "step", "runs", "avg_s", "max_s", "fails"
    );
    let mut rows = vec![];
    for (name, t) in totals {
        let average = format!("{:.1}", t.seconds / t.runs as f64);
        let line = format!(
            "{name:<14} {:>6} {average:>8} {:>8.1} {:>6}",
            t.runs, t.max, t.fails
        );
        rows.push((average.parse::<f64>().unwrap(), line));
    }
    rows.sort_by(|a, b| b.0.total_cmp(&a.0).then(b.1.cmp(&a.1)));
    for (_, line) in rows {
        println!("{line}");
    }
    Ok(true)
}

pub fn command(args: &[OsString]) -> ExitCode {
    let result = if args == ["metrics"] {
        timings()
    } else if args == ["proof", "collect"] {
        collect::collect()
    } else {
        proof(args[1] == "render")
    };
    match result {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(e) => {
            eprintln!("{}: {e}", args[0].to_string_lossy());
            ExitCode::FAILURE
        }
    }
}
