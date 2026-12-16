//! Offline policy for release-on-need. No git, network or publishing side effects.
use regex::Regex;
use serde::Deserialize;
use serde_json::{json, Value};
use std::{io, process::ExitCode, sync::LazyLock};

#[derive(Deserialize)]
struct Run {
    id: u64,
    name: String,
    status: String,
    conclusion: Option<String>,
}

fn checks(mut runs: Vec<Run>, required: Option<Vec<String>>) -> Value {
    // Keep the original order of names but use the highest id for each rerun.
    runs.sort_by_key(|r| r.id);
    let mut latest: Vec<Run> = Vec::new();
    for run in runs {
        if let Some(old) = latest.iter_mut().find(|old| old.name == run.name) {
            *old = run;
        } else {
            latest.push(run);
        }
    }
    for run in &latest {
        if run.status == "completed"
            && matches!(
                run.conclusion.as_deref(),
                Some(
                    "failure"
                        | "cancelled"
                        | "timed_out"
                        | "action_required"
                        | "stale"
                        | "startup_failure"
                )
            )
        {
            return json!([
                "blocked",
                format!(
                    "check '{}' concluded {}",
                    run.name,
                    run.conclusion.as_deref().unwrap()
                )
            ]);
        }
    }
    let required = required.unwrap_or_else(|| vec!["local-gate".into(), "public-readiness".into()]);
    for name in &required {
        let Some(run) = latest.iter().find(|r| &r.name == name) else {
            return json!([
                "pending",
                format!("required check '{name}' has not reported yet")
            ]);
        };
        if run.status != "completed" {
            return json!([
                "pending",
                format!("required check '{name}' is {}", run.status)
            ]);
        }
        if run.conclusion.as_deref() != Some("success") {
            return json!([
                "blocked",
                format!(
                    "required check '{name}' concluded {}",
                    run.conclusion.as_deref().unwrap_or("None")
                )
            ]);
        }
    }
    for run in &latest {
        if run.status != "completed" {
            return json!(["pending", format!("check '{}' is {}", run.name, run.status)]);
        }
    }
    json!([
        "pass",
        format!(
            "{} required checks green across {} check runs",
            required.len(),
            latest.len()
        )
    ])
}

fn workflow(
    event: &str,
    payload: &Value,
    candidate: &str,
    main: &str,
    ci: Option<String>,
) -> Value {
    let tip = main.chars().take(8).collect::<String>();
    if candidate != main {
        let short = candidate.chars().take(8).collect::<String>();
        return json!([
            false,
            format!("commit {short} is not the head of main ({tip})")
        ]);
    }
    if event == "workflow_run" {
        let run = &payload["workflow_run"];
        if run["event"] != "push" || run["head_branch"] != "main" {
            return json!([false, "triggering CI run was not a push to main"]);
        }
        if run["conclusion"] != "success" {
            return json!([
                false,
                format!(
                    "triggering CI run concluded {}",
                    run["conclusion"].as_str().unwrap_or("None")
                )
            ]);
        }
    } else if event != "workflow_dispatch" {
        return json!([false, "unknown trigger"]);
    }
    if ci.as_deref() != Some("success") {
        return json!([
            false,
            format!(
                "CI on {tip} concluded {}",
                ci.as_deref()
                    .filter(|s| !s.is_empty())
                    .unwrap_or("not completed")
            )
        ]);
    }
    json!([true, "CI succeeded on the head of main"])
}

#[derive(Deserialize)]
struct Commit {
    subject: String,
    #[serde(default)]
    body: String,
}

fn breaking(s: &str) -> bool {
    s.starts_with("BREAKING CHANGE:") || s.starts_with("BREAKING-CHANGE:")
}

const SECTIONS: [&str; 5] = [
    "Breaking changes",
    "Features",
    "Fixes",
    "Performance",
    "Other changes",
];
fn category(c: &Commit) -> usize {
    static HEADER: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^([A-Za-z]+)(?:\([^()\r\n]+\))?(!)?:[ \t]+\S").unwrap());
    let subject = c.subject.trim();
    let header = HEADER.captures(subject);
    if breaking(subject)
        || c.body.split('\n').any(breaking)
        || header.as_ref().is_some_and(|h| h.get(2).is_some())
    {
        return 0;
    }
    match header.map(|h| h[1].to_ascii_lowercase()).as_deref() {
        Some("feat") => 1,
        Some("fix") => 2,
        Some("perf") => 3,
        _ => 4,
    }
}

fn version(s: &str) -> Option<[u64; 3]> {
    let s = s.trim();
    let mut parts = s.strip_prefix('v').unwrap_or(s).split('.');
    let mut result = [0; 3];
    for part in &mut result {
        let field = parts.next()?;
        if (field.len() > 1 && field.starts_with('0')) || !field.bytes().all(|b| b.is_ascii_digit())
        {
            return None;
        }
        *part = field.parse().ok()?;
    }
    parts.next().is_none().then_some(result)
}

fn subject(s: &str) -> String {
    s.replace(
        |c: char| matches!(c,'\x00'..='\x08'|'\x0b'..='\x1f'|'\x7f'),
        "",
    )
    .split_whitespace()
    .collect::<Vec<_>>()
    .join(" ")
    .replace('&', "&amp;")
    .replace('<', "&lt;")
    .replace('>', "&gt;")
}

fn plan(
    repo: String,
    tags: Vec<String>,
    file: Option<String>,
    commits: Vec<Commit>,
) -> Option<Value> {
    static REPO: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+$").unwrap());
    if !REPO.is_match(&repo) {
        return None;
    }
    let mut groups: [Vec<String>; 5] = Default::default();
    for c in commits {
        groups[category(&c)].push(subject(&c.subject));
    }
    let Some(kind) = groups[..4].iter().position(|g| !g.is_empty()) else {
        return Some(Value::Null);
    };
    let last = tags
        .iter()
        .filter(|t| t.starts_with('v'))
        .filter_map(|t| version(t))
        .max();
    let current = last.unwrap_or_default();
    let [a, b, c] = current;
    let (bump, [x, y, z]) =
        if let Some(next) = file.as_deref().and_then(version).filter(|v| v > &current) {
            ("pyproject", next)
        } else if kind == 0 && a != 0 {
            ("major", [a.checked_add(1)?, 0, 0])
        } else if kind <= 1 {
            ("minor", [a, b.checked_add(1)?, 0])
        } else {
            ("patch", [a, b, c.checked_add(1)?])
        };
    let number = format!("{x}.{y}.{z}");
    let tag = format!("v{number}");
    let mut notes = format!("## careerbrew {number}\n\n");
    for (title, group) in SECTIONS.iter().zip(groups) {
        if !group.is_empty() {
            notes.push_str(&format!("### {title}\n\n"));
            for item in group {
                notes.push_str(&format!("- {item}\n"));
            }
            notes.push('\n');
        }
    }
    let previous = last.map(|_| format!("v{a}.{b}.{c}"));
    let link = match &previous {
        Some(old) => format!("compare/{old}...{tag}"),
        None => format!("commits/{tag}"),
    };
    notes.push_str(&format!(
        "**Full changelog**: https://github.com/{repo}/{link}\n"
    ));
    Some(json!({"version":number,"tag":tag,"bump":bump,"previous_tag":previous,"notes":notes}))
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "lowercase")]
enum Request {
    Workflow {
        event: String,
        payload: Value,
        candidate: String,
        main: String,
        ci: Option<String>,
    },
    Checks {
        runs: Vec<Run>,
        required: Option<Vec<String>>,
    },
    Plan {
        repo: String,
        tags: Vec<String>,
        file: Option<String>,
        commits: Vec<Commit>,
    },
}
fn main() -> ExitCode {
    let output = match serde_json::from_reader(io::stdin().lock()) {
        Ok(Request::Workflow {
            event,
            payload,
            candidate,
            main,
            ci,
        }) => Some(workflow(&event, &payload, &candidate, &main, ci)),
        Ok(Request::Checks { runs, required }) => Some(checks(runs, required)),
        Ok(Request::Plan {
            repo,
            tags,
            file,
            commits,
        }) => plan(repo, tags, file, commits),
        Err(_) => None,
    };
    match output {
        Some(value) => {
            println!("{value}");
            ExitCode::SUCCESS
        }
        None => {
            eprintln!("release-checks: invalid request");
            ExitCode::from(2)
        }
    }
}
