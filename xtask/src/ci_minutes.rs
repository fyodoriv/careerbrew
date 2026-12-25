// Named exception to clippy.toml: these stamps are not saved career data (#2095).
#![allow(clippy::disallowed_methods)]
//! Group PR workflow runs by branch and SHA, including cancelled jobs with steps.
use chrono::DateTime;
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Run {
    head_branch: String,
    head_sha: String,
    created_at: String,
    updated_at: String,
    workflow_name: String,
    database_id: u64,
    status: String,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Job {
    conclusion: String,
    steps: Vec<serde_json::Value>,
    started_at: String,
    completed_at: String,
}
#[derive(Deserialize)]
struct Jobs {
    jobs: Vec<Job>,
}

fn gh<T: serde::de::DeserializeOwned>(args: &[&str]) -> Result<T, String> {
    let data = super::output("gh", args).ok_or("could not read GitHub Actions history")?;
    serde_json::from_str(&data).map_err(|_| "invalid GitHub Actions response".into())
}

fn median(mut values: Vec<f64>) -> f64 {
    values.sort_by(f64::total_cmp);
    let n = values.len();
    (values[n / 2] + values[(n - 1) / 2]) / 2.0
}

fn cost(runs: Vec<Run>) -> Result<BTreeMap<String, (usize, f64)>, String> {
    let mut totals = BTreeMap::new();
    for run in runs {
        let jobs: Jobs = gh(&[
            "run",
            "view",
            &run.database_id.to_string(),
            "--json",
            "jobs",
        ])?;
        for job in jobs.jobs {
            if job.conclusion == "skipped" || job.steps.is_empty() {
                continue;
            }
            let parse = |s: &str| DateTime::parse_from_rfc3339(s).map_err(|_| "invalid job time");
            let duration = parse(&job.completed_at)? - parse(&job.started_at)?;
            let row = totals.entry(run.workflow_name.clone()).or_insert((0, 0.0));
            row.0 += 1;
            row.1 += duration.num_microseconds().ok_or("duration overflow")? as f64 / 60_000_000.0;
        }
    }
    Ok(totals)
}

pub fn report(args: &[String]) -> Result<(), String> {
    let mut count = 20;
    let mut window = None;
    for pair in args.chunks(2) {
        match pair {
            [key, v] if key == "--count" => {
                count = v.parse::<usize>().map_err(|_| "invalid count")?;
                if count == 0 {
                    return Err("count must be positive".into());
                }
            }
            [key, v] if window.is_none() && (key == "--before" || key == "--after") => {
                window = Some((key == "--before", v))
            }
            _ => return Err("invalid time window".into()),
        }
    }
    let (before, at) = window.ok_or("missing time window")?;
    let when = format!("{}{at}", if before { "<=" } else { ">" });
    let mut runs: Vec<Run> = gh(&[
        "run",
        "list",
        "--event",
        "pull_request",
        "--created",
        &when,
        "--limit",
        "200",
        "--json",
        "headBranch,headSha,createdAt,updatedAt,workflowName,databaseId,status",
    ])?;
    if !before && runs.len() == 200 {
        return Err(
            "The start of the after window may be truncated. Narrow the query before comparing."
                .into(),
        );
    }
    runs.sort_by(|a, b| {
        if before {
            b.created_at.cmp(&a.created_at)
        } else {
            a.created_at.cmp(&b.created_at)
        }
    });
    let mut groups: Vec<Vec<Run>> = Vec::new();
    for run in runs {
        if let Some(group) = groups
            .iter_mut()
            .find(|g| g[0].head_branch == run.head_branch && g[0].head_sha == run.head_sha)
        {
            group.push(run)
        } else {
            groups.push(vec![run])
        }
    }
    groups.retain(|g| {
        g.iter().any(|r| r.workflow_name == "CI")
            && (!before
                || g.iter()
                    .all(|r| r.status == "completed" && r.updated_at <= *at))
    });
    groups.truncate(count);
    if groups.len() != count || groups.iter().flatten().any(|r| r.status != "completed") {
        return Err(format!(
            "Need {count} complete pushes. Wait for this window to finish."
        ));
    }
    let mut rows = Vec::new();
    let mut workflows = BTreeSet::new();
    for group in groups {
        let sha = group[0].head_sha.chars().take(12).collect::<String>();
        let row = cost(group)?;
        print!("{sha}");
        for (name, (jobs, total)) in &row {
            print!(" {name}={jobs} jobs/{total:.3} min");
            workflows.insert(name.clone());
        }
        println!();
        rows.push(row);
    }
    println!("{count} pushes, medians including cancellations");
    for name in workflows {
        let jobs = median(
            rows.iter()
                .map(|r| r.get(&name).map_or(0., |v| v.0 as f64))
                .collect(),
        );
        let minutes = median(
            rows.iter()
                .map(|r| r.get(&name).map_or(0., |v| v.1))
                .collect(),
        );
        println!("{name}: {jobs} jobs, {minutes:.3} job-minutes");
    }
    let total = median(rows.iter().map(|r| r.values().map(|p| p.1).sum()).collect());
    println!("Total: {total:.3} job-minutes");
    Ok(())
}
