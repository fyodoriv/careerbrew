//! Each invocation owns its checkout path, output destination and polling deadline.
use super::{
    checks, latest_tag, plan, programs, reject_trigger, reports_later, valid_repo, workflow,
    Commit, Run,
};
use serde_json::Value;
use std::{
    collections::HashMap,
    env, fs,
    io::{Read, Seek, Write},
    path::Path,
    process::{Command, ExitCode, Stdio},
    thread,
    time::{Duration, Instant},
};
use wait_timeout::ChildExt;

pub(super) type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

struct Driver {
    repo: String,
    dir: String,
    output: String,
}

pub(super) fn run() -> ExitCode {
    let mut args = env::args().skip(1);
    let action = args.next().unwrap();
    let mut options = HashMap::new();
    while let Some(key) = args.next() {
        let Some(value) = args.next() else {
            return invalid();
        };
        if value.contains(['\r', '\n']) || options.insert(key, value).is_some() {
            return invalid();
        }
    }
    let Some(repo) = options.remove("--repo").filter(|s| valid_repo(s)) else {
        return invalid();
    };
    let driver = Driver {
        repo,
        dir: options.remove("--repo-dir").unwrap_or_else(|| ".".into()),
        output: options.remove("--github-output").unwrap_or_default(),
    };
    let result = match action.as_str() {
        "programs" => {
            if !options.is_empty() {
                return invalid();
            }
            programs::finish(&driver.repo, &driver.dir)
        }
        "gate" => {
            let Some(event) = options.remove("--event") else {
                return invalid();
            };
            let path = options.remove("--event-json").unwrap_or_default();
            let Ok(wait) = options
                .remove("--wait-seconds")
                .unwrap_or_else(|| "180".into())
                .parse()
            else {
                return invalid();
            };
            let Ok(interval) = options
                .remove("--interval")
                .unwrap_or_else(|| "15".into())
                .parse::<u64>()
            else {
                return invalid();
            };
            if !options.is_empty()
                || interval == 0
                || !matches!(event.as_str(), "workflow_run" | "workflow_dispatch")
            {
                return invalid();
            }
            driver.gate(
                &event,
                &path,
                Duration::from_secs(wait),
                Duration::from_secs(interval),
            )
        }
        "plan" => {
            let (Some(sha), Some(notes)) = (options.remove("--sha"), options.remove("--notes"))
            else {
                return invalid();
            };
            if !options.is_empty() || sha.starts_with('-') {
                return invalid();
            }
            driver.plan(&sha, &notes)
        }
        _ => return invalid(),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("release-on-need: {e}");
            ExitCode::FAILURE
        }
    }
}

fn invalid() -> ExitCode {
    eprintln!("release-on-need: invalid gate or plan arguments");
    ExitCode::from(2)
}

fn pushed_to_main(run: &Value) -> bool {
    run["event"] == "push" && run["head_branch"] == "main"
}

fn suite(run: &Value) -> Option<u64> {
    run["check_suite_id"].as_u64()
}

/// Another branch at the same commit must not hold a release back or let one pass.
/// A check of another service has no workflow run, so it stays.
fn drop_other_runs(checks: &mut Vec<Run>, runs: &[Value]) {
    let other: Vec<_> = runs
        .iter()
        .filter(|run| !pushed_to_main(run))
        .filter_map(suite)
        .collect();
    checks.retain(|check| {
        !check
            .check_suite
            .as_ref()
            .is_some_and(|s| other.contains(&s.id))
    });
}

/// The check suites of the unfinished push runs whose end starts this gate again.
fn starting_suites(runs: &[Value]) -> Vec<u64> {
    let starts = [
        ".github/workflows/ci.yml",
        ".github/workflows/public-readiness.yml",
    ];
    runs.iter()
        .filter(|run| run["status"] != "completed" && pushed_to_main(run))
        .filter(|run| run["path"].as_str().is_some_and(|p| starts.contains(&p)))
        .filter_map(suite)
        .collect()
}

/// One line on the page of the run.
pub(super) fn job_summary(line: &str) -> Result<()> {
    let Some(path) = env::var_os("GITHUB_STEP_SUMMARY") else {
        return Ok(());
    };
    let mut file = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?;
    writeln!(file, "{}", line.replace(['\r', '\n'], " "))?;
    Ok(())
}

/// One plain sentence, so a release that did not happen is seen.
fn summary(reason: &str) -> Result<()> {
    job_summary(&format!("No release: {reason}."))
}

// Spool large check histories and logs without blocking a child on a full pipe.
pub(super) fn command(tool: &str, args: &[&str], dir: &str) -> Result<String> {
    let mut file = tempfile::tempfile()?;
    let mut child = Command::new(tool)
        .current_dir(dir)
        .args(args)
        .stdin(Stdio::null())
        .stdout(file.try_clone()?)
        .stderr(Stdio::null())
        .spawn()?;
    match child.wait_timeout(Duration::from_secs(120)) {
        Ok(Some(status)) if status.success() => {}
        Ok(Some(_)) => return Err(format!("{tool} failed").into()),
        _ => {
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!("{tool} timed out").into());
        }
    }
    file.rewind()?;
    let mut text = String::new();
    file.read_to_string(&mut text)?;
    Ok(text)
}

pub(super) fn api(args: &[&str]) -> Result<Value> {
    Ok(serde_json::from_str(&command("gh", args, ".")?)?)
}

impl Driver {
    fn git(&self, args: &[&str]) -> Result<String> {
        Ok(command("git", args, &self.dir)?.trim().to_owned())
    }

    fn fetch_tip(&self) -> Result<String> {
        self.git(&[
            "fetch",
            "--quiet",
            "--force",
            "origin",
            "+refs/heads/main:refs/remotes/origin/main",
            "+refs/tags/*:refs/tags/*",
        ])?;
        self.git(&["rev-parse", "origin/main"])
    }

    fn outputs(&self, pairs: &[(&str, &str)]) -> Result<()> {
        if !self.output.is_empty() {
            let mut out = fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&self.output)?;
            for (key, value) in pairs {
                writeln!(out, "{key}={value}")?;
            }
        }
        Ok(())
    }

    fn skip(&self, key: &str, reason: &str) -> Result<()> {
        self.outputs(&[(key, "false")])?;
        println!(
            "::notice::release-on-need: {}; nothing released",
            reason.replace(['\r', '\n'], " ")
        );
        summary(reason)
    }

    fn required(&self) -> Option<Vec<String>> {
        let data = api(&[
            "api",
            &format!("repos/{}/branches/main/protection", self.repo),
        ])
        .ok()?;
        let rules = &data["required_status_checks"];
        let mut names: Vec<_> = rules["checks"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|check| check["context"].as_str())
            .filter(|name| !name.is_empty())
            .map(str::to_owned)
            .collect();
        if names.is_empty() {
            names = serde_json::from_value(rules["contexts"].clone()).ok()?;
        }
        (!names.is_empty()).then_some(names)
    }

    fn ci(&self, tip: &str) -> Result<Option<String>> {
        let data = api(&[
            "api",
            "-X",
            "GET",
            &format!("repos/{}/actions/workflows/ci.yml/runs", self.repo),
            "-f",
            "branch=main",
            "-f",
            "event=push",
            "-f",
            &format!("head_sha={tip}"),
            "-f",
            "per_page=10",
        ])?;
        let latest = data["workflow_runs"]
            .as_array()
            .ok_or("missing workflow runs")?
            .iter()
            .max_by_key(|run| run["id"].as_u64().unwrap_or_default());
        Ok(latest
            .filter(|r| r["status"] == "completed")
            .and_then(|r| r["conclusion"].as_str())
            .map(str::to_owned))
    }

    fn runs(&self, tip: &str) -> Result<Vec<Run>> {
        let lines = command(
            "gh",
            &[
                "api",
                "--paginate",
                &format!("repos/{}/commits/{tip}/check-runs?per_page=100", self.repo),
                "--jq",
                ".check_runs[]",
            ],
            ".",
        )?;
        Ok(lines
            .lines()
            .filter(|line| !line.trim().is_empty())
            .map(serde_json::from_str)
            .collect::<std::result::Result<_, _>>()?)
    }

    /// Every workflow run of the commit, of all branches and events.
    fn workflow_runs(&self, tip: &str) -> Result<Vec<Value>> {
        let pages = command(
            "gh",
            &[
                "api",
                "--paginate",
                &format!(
                    "repos/{}/actions/runs?head_sha={tip}&per_page=100",
                    self.repo
                ),
            ],
            ".",
        )?;
        let mut runs = vec![];
        for page in serde_json::Deserializer::from_str(&pages).into_iter::<Value>() {
            let page = page?;
            let rows = page["workflow_runs"]
                .as_array()
                .ok_or("missing workflow runs")?;
            runs.extend_from_slice(rows);
        }
        Ok(runs)
    }

    fn gate(&self, event: &str, path: &str, wait: Duration, interval: Duration) -> Result<()> {
        let payload: Value = if path.is_empty() {
            Value::Null
        } else {
            serde_json::from_slice(&fs::read(path)?)?
        };
        let main = self.fetch_tip()?;
        let candidate = if event == "workflow_run" {
            payload["workflow_run"]["head_sha"]
                .as_str()
                .filter(|s| !s.is_empty())
                .unwrap_or(&main)
        } else {
            &main
        };
        // Reject a stale or unsuccessful trigger before asking for check runs.
        if let Some(reason) = reject_trigger(event, &payload, candidate, &main) {
            return self.skip("release", &reason);
        }
        let required = self.required();
        let start = Instant::now();
        loop {
            let tip = self.fetch_tip()?;
            if tip != main {
                return self.skip(
                    "release",
                    &format!("main moved to {} while waiting", &tip[..8]),
                );
            }
            let unavailable = || {
                self.skip(
                    "release",
                    &format!("could not verify checks on {}", &tip[..8]),
                )
            };
            let Ok(ci) = self.ci(&tip) else {
                return unavailable();
            };
            let completed = ci.is_some();
            let status = workflow(event, &payload, candidate, &tip, ci);
            if status[0] != true && completed {
                return self.skip("release", status[1].as_str().unwrap());
            }
            let Ok(mut runs) = self.runs(&tip) else {
                return unavailable();
            };
            // Read after the check runs, so that each of their runs is in the list.
            let Ok(all) = self.workflow_runs(&tip) else {
                return unavailable();
            };
            drop_other_runs(&mut runs, &all);
            let waited = start.elapsed() >= wait;
            let later = waited && reports_later(&runs, &starting_suites(&all));
            let check = checks(runs, required.clone());
            let detail = check[1].as_str().unwrap();
            if status[0] == true && check[0] == "pass" {
                self.outputs(&[("release", "true"), ("sha", &tip)])?;
                println!(
                    "release-on-need: safe gate passed for {} ({detail})",
                    &tip[..8]
                );
                return Ok(());
            }
            if check[0] == "blocked" {
                return self.skip("release", detail);
            }
            if waited {
                // Red only when no later run of the gate comes. The end of CI or public-readiness
                // starts another one.
                if status[0] != true || later {
                    return self.skip("release", &format!("still waiting: {detail}"));
                }
                let reason = format!("the wait time is over: {detail}");
                self.outputs(&[("release", "false")])?;
                summary(&reason)?;
                return Err(format!("{reason}; nothing released").into());
            }
            thread::sleep(interval);
        }
    }

    fn commits(&self, range: &str) -> Result<Vec<Commit>> {
        let log = command(
            "git",
            &["log", "--no-merges", "--format=%H%x1f%s%x1f%b%x1e", range],
            &self.dir,
        )?;
        let mut commits = vec![];
        for record in log.split('\x1e').filter(|r| !r.trim().is_empty()) {
            let parts: Vec<_> = record.trim_matches(['\r', '\n']).split('\x1f').collect();
            let [_, subject, body] = parts.as_slice() else {
                return Err("unexpected git log record".into());
            };
            commits.push(Commit {
                subject: (*subject).into(),
                body: (*body).into(),
            });
        }
        Ok(commits)
    }

    fn plan(&self, revision: &str, notes: &str) -> Result<()> {
        let tip = self.fetch_tip()?;
        let sha = self.git(&["rev-parse", "--verify", revision])?;
        if sha != tip {
            return self.skip(
                "needed",
                &format!(
                    "{} is no longer the head of main ({})",
                    sha.chars().take(8).collect::<String>(),
                    &tip[..8]
                ),
            );
        }
        let tags: Vec<String> = self
            .git(&["tag", "--merged", &sha, "--list"])?
            .lines()
            .map(str::to_owned)
            .collect();
        let previous = latest_tag(&tags).map(|[a, b, c]| format!("v{a}.{b}.{c}"));
        let range = previous
            .as_ref()
            .map(|tag| format!("{tag}..{sha}"))
            .unwrap_or_else(|| sha.clone());
        let commits = self.commits(&range)?;
        let count = commits.len();
        let project = careerbrew_xtask::project::table(|path| {
            self.git(&["show", &format!("{sha}:{path}")]).ok()
        });
        if project.is_empty() {
            return Err(format!("no project manifest at {sha}").into());
        }
        let file = project
            .get("version")
            .and_then(toml::Value::as_str)
            .map(str::to_owned);
        let result = plan(self.repo.clone(), tags, file, commits).ok_or("invalid release plan")?;
        let since = previous.as_deref().unwrap_or("the first commit");
        if result.is_null() {
            self.outputs(&[("needed", "false")])?;
            println!("::notice::release-on-need: no feat, fix, perf or breaking commit since {since}; nothing to release");
            return Ok(());
        }
        let field = |key: &str| result[key].as_str().unwrap();
        if let Some(parent) = Path::new(notes).parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(notes, field("notes"))?;
        self.outputs(&[
            ("needed", "true"),
            ("version", field("version")),
            ("tag", field("tag")),
            ("bump", field("bump")),
            ("notes", notes),
            ("sha", &sha),
        ])?;
        println!(
            "release-on-need: {} ({}, {count} commit(s) since {since})",
            field("tag"),
            field("bump")
        );
        Ok(())
    }
}
