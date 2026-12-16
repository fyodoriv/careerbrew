//! Read-only checkup probes. Only push runs for the exact tip count.
use std::{
    env,
    process::{Command, ExitCode},
};

fn setting(key: &str, default: &str) -> String {
    env::var(key)
        .ok()
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| default.to_owned())
}

fn unavailable(why: &str) -> ExitCode {
    println!("hosted-gate: unavailable: {why}, so run the gate here -> fix: CHECKUP_LOCAL_GATE=1 scripts/checkup.sh");
    ExitCode::FAILURE
}

fn has_gh() -> bool {
    use std::os::unix::fs::PermissionsExt;
    env::split_paths(&env::var_os("PATH").unwrap_or_default()).any(|dir| {
        dir.join("gh")
            .metadata()
            .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    })
}

pub fn gate() -> ExitCode {
    if !has_gh() {
        return unavailable("gh is not installed (brew install gh)");
    }
    let branch = setting("HOSTED_GATE_BRANCH", "main");
    let mut tip = setting("HOSTED_GATE_TIP", "");
    if tip.is_empty() {
        if let Ok(result) = Command::new("git")
            .args(["ls-remote", "origin", &format!("refs/heads/{branch}")])
            .output()
        {
            if result.status.success() {
                tip = String::from_utf8_lossy(&result.stdout)
                    .split_whitespace()
                    .next()
                    .unwrap_or_default()
                    .to_owned();
            }
        }
        if tip.is_empty() {
            return unavailable(&format!(
                "cannot read {branch}'s tip from origin (offline?)"
            ));
        }
    }
    let short = &tip[..tip.floor_char_boundary(8)];
    let prefix = format!("hosted-gate: {branch} {short}");
    let mut passed = Vec::new();
    let mut failed = Vec::new();
    let mut pending = Vec::new();
    for wf in ["ci.yml", "public-readiness.yml"] {
        let result = Command::new("gh").args(["run","list","--workflow",wf,"--branch",&branch,"--event","push","--commit",&tip,"--limit","5","--json","databaseId,status,conclusion","-q",r#".[] | [.databaseId, .status, (if (.conclusion // "") == "" then "-" else .conclusion end)] | @tsv"#]).output();
        let Some(result) = result.ok().filter(|o| o.status.success()) else {
            return unavailable(
                "gh could not read the runs (signed out or offline? gh auth status)",
            );
        };
        let rows = String::from_utf8_lossy(&result.stdout);
        let row = rows
            .lines()
            .filter(|line| !line.is_empty())
            .map(|line| line.split('\t').collect::<Vec<_>>())
            .find(|row| !matches!(row.as_slice(), [_, "completed", "skipped" | "cancelled"]));
        match row.as_deref() {
            None => pending.push(format!("{wf} has no run for {short} yet -> wait: gh run list --workflow {wf} --branch {branch}")),
            Some([id,"completed","success"]) => passed.push(format!("{wf} run {id}")),
            Some([id,"completed",other]) => failed.push(format!("{wf} {other} (run {id}) -> read it: gh run view {id} --log-failed")),
            Some([id,status,_]) => pending.push(format!("{wf} run {id} is {status} -> wait: gh run watch {id}")),
            _ => return unavailable("invalid run data"),
        }
    }
    if passed.len() == 2 {
        println!("{prefix} passed ({})", passed.join(", "));
        return ExitCode::SUCCESS;
    }
    for failure in failed {
        println!("{prefix} {failure}");
    }
    for wait in pending {
        println!("{prefix} pending: {wait}");
    }
    ExitCode::FAILURE
}

pub fn prs() -> ExitCode {
    let result=Command::new(setting("GH_BIN","gh")).args(["pr","list","--state","open","--json","number,title,isDraft,mergeable,headRefName,updatedAt","-q",r#".[] | "\(.number)\t\(.isDraft)\t\(.mergeable)\t\(.headRefName)\t\(.updatedAt[0:10])\t\(.title)""#]).output();
    let Ok(out) = result else {
        println!("FAIL  gh is missing, so open PRs were not checked -> fix: brew install gh && gh auth login");
        return ExitCode::from(2);
    };
    let rows = String::from_utf8_lossy(&out.stdout);
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        let reason = rows.lines().chain(err.lines()).next().unwrap_or_default();
        println!("FAIL  could not list open PRs: {reason} -> fix: gh auth status (outside the agent sandbox)");
        return ExitCode::from(2);
    }
    if rows.trim_end_matches('\n').is_empty() {
        println!("ok    no open pull requests");
        return ExitCode::SUCCESS;
    }
    for row in rows.lines() {
        let fields = row.splitn(6, '\t').collect::<Vec<_>>();
        let [num, draft, mergeable, branch, updated, title] = fields.as_slice() else {
            println!("FAIL  invalid open PR data");
            return ExitCode::from(2);
        };
        let (draft_label, mut next) = if *draft == "true" {
            (
                ", draft",
                "finish the remaining work, mark it ready, then merge".to_owned(),
            )
        } else {
            ("", "review, then merge when the gate is green".to_owned())
        };
        let mut conflict = "";
        if *mergeable == "CONFLICTING" {
            conflict = ", conflicts with main";
            next=format!("merge main into {branch} and resolve the conflicts, run scripts/check.sh, then {next}");
        }
        println!("OPEN  #{num} {title} (branch {branch}, updated {updated}{draft_label}{conflict})\n      next: {next}");
    }
    println!("-> finish open PRs before new work: gh pr checkout <number>");
    ExitCode::FAILURE
}
