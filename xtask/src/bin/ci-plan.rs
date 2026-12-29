//! CI planning only. Never check out a head, run a gate or merge.
#[path = "../ci_minutes.rs"]
mod ci_minutes;
use serde::Deserialize;
use std::{
    env,
    io::{Read, Seek},
    process::{Command, ExitCode, Stdio},
    time::Duration,
};
use wait_timeout::ChildExt;

fn output(tool: &str, args: &[&str]) -> Option<String> {
    let mut file = tempfile::tempfile().ok()?;
    let mut child = Command::new(tool)
        .args(args)
        .stdout(file.try_clone().ok()?)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    match child.wait_timeout(Duration::from_secs(90)) {
        Ok(Some(status)) if status.success() => {}
        Ok(Some(_)) => return None,
        _ => {
            let _ = child.kill();
            let _ = child.wait();
            return None;
        }
    }
    file.rewind().ok()?;
    let mut out = String::new();
    file.read_to_string(&mut out).ok()?;
    Some(out.trim_end_matches('\n').to_string())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Pr {
    number: u64,
    state: String,
    is_draft: bool,
    base_ref_name: String,
    head_ref_oid: String,
}

fn fetch(remote: &str, reference: &str) -> Option<String> {
    output("git", &["fetch", "-q", "--", remote, reference])?;
    output("git", &["rev-parse", "--verify", "FETCH_HEAD"])
}

fn gate_file(path: &str) -> bool {
    matches!(
        path,
        "scripts/check.sh"
            | "scripts/input-key.sh"
            | "scripts/checksum.sh"
            | "scripts/e2e.sh"
            | "tests/e2e/lib.sh"
    ) || (path.starts_with("web/playwright") && path.ends_with(".config.ts"))
}

fn plan(numbers: &[String]) -> Result<(), String> {
    let max = env::var("BATCH_GATE_MAX")
        .unwrap_or_else(|_| "4".into())
        .parse::<usize>()
        .map_err(|_| "invalid batch limit")?;
    let remote = env::var("BATCH_GATE_REMOTE")
        .ok()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "origin".into());
    if numbers.is_empty() {
        return Err("no PRs".into());
    }
    if numbers.len() > max {
        return Err(format!(
            "{} PRs, a batch holds at most {max}",
            numbers.len()
        ));
    }
    let mut heads = Vec::new();
    let mut refused = Vec::new();
    for n in numbers {
        if n.is_empty() || !n.bytes().all(|c| c.is_ascii_digit()) {
            return Err(format!("not a PR number: {n}"));
        }
        let body = output(
            "gh",
            &[
                "pr",
                "view",
                n,
                "--json",
                "number,state,isDraft,baseRefName,headRefOid,url",
            ],
        )
        .ok_or_else(|| format!("could not read PR #{n} with gh"))?;
        let pr: Pr = serde_json::from_str(&body).map_err(|_| format!("could not parse PR #{n}"))?;
        if pr.number.to_string() != *n {
            return Err(format!("unexpected identity for PR #{n}"));
        }
        if pr.state != "OPEN" {
            refused.push(format!("#{n} is {}", pr.state))
        }
        if pr.is_draft {
            refused.push(format!("#{n} is a draft"))
        }
        if pr.base_ref_name != "main" {
            refused.push(format!("#{n} targets {}, not main", pr.base_ref_name))
        }
        heads.push(pr);
    }
    if !refused.is_empty() {
        return Err(refused.join("; "));
    }
    let base = fetch(&remote, "main").ok_or_else(|| format!("git fetch {remote} main failed"))?;
    let mut plans = Vec::new();
    for pr in heads {
        let n = pr.number;
        let sha = fetch(&remote, &format!("refs/pull/{n}/head"))
            .ok_or_else(|| format!("could not fetch PR #{n}"))?;
        if sha != pr.head_ref_oid {
            return Err(format!(
                "PR #{n} head moved while reading it ({sha}, gh said {})",
                pr.head_ref_oid
            ));
        }
        let paths = output(
            "git",
            &[
                "diff",
                "--no-renames",
                "--name-only",
                "-z",
                &format!("{base}...{sha}"),
            ],
        )
        .ok_or_else(|| format!("could not list the files PR #{n} changes"))?;
        let mut stories = Vec::new();
        for path in paths.split_terminator('\0') {
            if gate_file(path) {
                refused.push(format!("#{n} touches {path} (ship it alone)"))
            }
            if path.starts_with("tests/e2e/us-") && path.ends_with(".sh") {
                stories.push(path)
            }
        }
        plans.push(serde_json::json!({"number":n,"head":sha,"stories":stories}));
    }
    if !refused.is_empty() {
        return Err(refused.join("; "));
    }
    println!("{}", serde_json::json!({"base":base,"candidates":plans}));
    Ok(())
}

fn main() -> ExitCode {
    let args = env::args().skip(1).collect::<Vec<_>>();
    match args.first().map(String::as_str) {
        Some("batch") => match plan(&args[1..]) {
            Ok(()) => ExitCode::SUCCESS,
            Err(message) => {
                println!("batch-gate: refused: {message}");
                ExitCode::from(2)
            }
        },
        Some("minutes") => match ci_minutes::report(&args[1..]) {
            Ok(()) => ExitCode::SUCCESS,
            Err(message) => {
                eprintln!("{message}");
                ExitCode::FAILURE
            }
        },
        _ => {
            eprintln!(
                "usage: ci-plan batch PR... | minutes (--before TIME | --after TIME) [--count N]"
            );
            ExitCode::from(2)
        }
    }
}
