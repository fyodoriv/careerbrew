//! Offline policy replay by default. The gate and plan commands never publish.
//! `programs` starts the build of a missing ready program.
#[path = "release-checks/driver.rs"]
mod driver;
#[path = "release-checks/programs.rs"]
mod programs;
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
    #[serde(default)]
    check_suite: Option<Suite>,
}

#[derive(Deserialize)]
struct Suite {
    id: u64,
}

const DEFAULT_CHECKS: [&str; 2] = ["local-gate", "public-readiness"];

/// The check runs of `release-on-need.yml` and `release-program.yml`. Both put them on the head of
/// main, so a gate that counts them waits for itself and no release ever starts (#3311).
fn release_job(name: &str) -> bool {
    matches!(name, "release-on-need" | "add the ready programs")
        || name.starts_with("ready program (")
}

/// Whether a later run of the gate still comes: `suites` holds the unfinished push runs of the
/// workflows that start it, and each unfinished check is one of theirs.
fn reports_later(runs: &[Run], suites: &[u64]) -> bool {
    !suites.is_empty()
        && runs
            .iter()
            .filter(|run| run.status != "completed" && !release_job(&run.name))
            .all(|run| {
                run.check_suite
                    .as_ref()
                    .is_some_and(|suite| suites.contains(&suite.id))
            })
}

fn checks(mut runs: Vec<Run>, required: Option<Vec<String>>) -> Value {
    runs.retain(|run| !release_job(&run.name));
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
    let required = required.unwrap_or_else(|| DEFAULT_CHECKS.map(String::from).to_vec());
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

fn reject_trigger(event: &str, payload: &Value, candidate: &str, main: &str) -> Option<String> {
    if candidate != main {
        let short = candidate.chars().take(8).collect::<String>();
        let tip = main.chars().take(8).collect::<String>();
        return Some(format!("commit {short} is not the head of main ({tip})"));
    }
    if event == "workflow_run" {
        let run = &payload["workflow_run"];
        if run["event"] != "push" || run["head_branch"] != "main" {
            return Some("triggering CI run was not a push to main".into());
        }
        if run["conclusion"] != "success" {
            return Some(format!(
                "triggering CI run concluded {}",
                run["conclusion"].as_str().unwrap_or("None")
            ));
        }
    } else if event != "workflow_dispatch" {
        return Some("unknown trigger".into());
    }
    None
}

fn workflow(
    event: &str,
    payload: &Value,
    candidate: &str,
    main: &str,
    ci: Option<String>,
) -> Value {
    if let Some(reason) = reject_trigger(event, payload, candidate, main) {
        return json!([false, reason]);
    }
    let tip = main.chars().take(8).collect::<String>();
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

fn valid_repo(repo: &str) -> bool {
    static REPO: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+$").unwrap());
    REPO.is_match(repo)
}

fn latest_tag(tags: &[String]) -> Option<[u64; 3]> {
    tags.iter()
        .filter(|t| t.starts_with('v'))
        .filter_map(|t| version(t))
        .max()
}

// GitHub refuses release notes over 125,000 characters.
const LISTED_CHANGES: usize = 200;
const NOTES_BYTES: usize = 100_000;

fn plan(
    repo: String,
    tags: Vec<String>,
    file: Option<String>,
    commits: Vec<Commit>,
) -> Option<Value> {
    if !valid_repo(&repo) {
        return None;
    }
    let mut groups: [Vec<String>; 5] = Default::default();
    for c in commits {
        groups[category(&c)].push(subject(&c.subject));
    }
    let Some(kind) = groups[..4].iter().position(|g| !g.is_empty()) else {
        return Some(Value::Null);
    };
    let last = latest_tag(&tags);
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
    let heading = format!("## careerbrew {number}\n\n");
    let mut notes = heading.clone();
    let total: usize = groups.iter().map(Vec::len).sum();
    for (title, group) in SECTIONS.iter().zip(&groups) {
        if !group.is_empty() {
            notes.push_str(&format!("### {title}\n\n"));
            for item in group {
                notes.push_str(&format!("- {item}\n"));
            }
            notes.push('\n');
        }
    }
    if total > LISTED_CHANGES || notes.len() > NOTES_BYTES {
        notes = format!("{heading}This release holds {total} changes, too many to list here.\n\n");
        for (title, group) in SECTIONS.iter().zip(&groups) {
            if !group.is_empty() {
                notes.push_str(&format!("- {title}: {}\n", group.len()));
            }
        }
        notes.push('\n');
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
    if std::env::args_os().len() > 1 {
        return driver::run();
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_versions_only() {
        for (text, expected) in [
            ("0.0.0", [0, 0, 0]),
            ("v1.2.3", [1, 2, 3]),
            ("0.10.0", [0, 10, 0]),
        ] {
            assert_eq!(version(text), Some(expected));
        }
        for text in [
            "1.2",
            "v1.2.3-rc1",
            "v01.2.3",
            "archive/ci-cache-rust-trial",
            "pre-revamp-2026-12",
            "",
        ] {
            assert_eq!(version(text), None);
        }
    }

    #[test]
    fn release_headers_and_breaking_footers() {
        let classify = |s: &str, b: &str| {
            category(&Commit {
                subject: s.into(),
                body: b.into(),
            })
        };
        for (kind, subjects) in [
            (
                0,
                &[
                    "feat!: break the api",
                    "fix(core)!: break the api",
                    "chore!: drop node 18",
                    "BREAKING CHANGE: config moved",
                ][..],
            ),
            (1, &["feat: add a thing", "feat(web): add a thing"]),
            (2, &["fix: repair a thing", "fix(cli): repair a thing"]),
            (3, &["perf: speed up a thing", "perf(db): speed up a thing"]),
            (
                4,
                &[
                    "docs: update readme",
                    "chore: bump deps",
                    "test: add a test",
                    "refactor: tidy up",
                    "ci: adjust workflow",
                    "style: whitespace",
                    "revert: undo a thing",
                    "feature: not the feat type",
                    "feat:no space after colon",
                    "Update stuff",
                    "",
                ],
            ),
        ] {
            for s in subjects {
                assert_eq!(classify(s, ""), kind, "{s}");
            }
        }
        assert_eq!(
            classify(
                "refactor: move config",
                "Some details.\n\nBREAKING CHANGE: settings moved"
            ),
            0
        );
        assert_eq!(
            classify("fix: adjust parser", "BREAKING-CHANGE: old flag removed"),
            0
        );
        assert_eq!(
            classify(
                "docs: explain migration",
                "mentions BREAKING CHANGE: inline only"
            ),
            4
        );
    }

    #[test]
    fn highest_bump_and_first_release() {
        let decide = |subjects: &[&str], tags: &[&str], file: &str| {
            let commits = subjects
                .iter()
                .map(|s| Commit {
                    subject: (*s).into(),
                    body: String::new(),
                })
                .collect();
            plan(
                "example/project".into(),
                tags.iter().map(|t| (*t).into()).collect(),
                Some(file.into()),
                commits,
            )
            .unwrap()
        };
        for (s, base, next) in [
            ("feat!: x", "0.4.2", "0.5.0"),
            ("feat!: x", "1.4.2", "2.0.0"),
            ("feat: x", "0.4.2", "0.5.0"),
            ("feat: x", "1.4.2", "1.5.0"),
            ("fix: x", "0.4.2", "0.4.3"),
            ("perf: x", "1.4.2", "1.4.3"),
        ] {
            assert_eq!(decide(&[s], &[&format!("v{base}")], base)["version"], next);
        }
        let mixed = ["docs: a", "fix: b", "feat: c", "chore!: drop support"];
        for (subjects, base, next, bump) in [
            (&mixed[..3], "0.1.0", "0.2.0", "minor"),
            (&mixed[..], "0.1.0", "0.2.0", "minor"),
            (&mixed[..], "1.1.0", "2.0.0", "major"),
        ] {
            let result = decide(subjects, &[&format!("v{base}")], base);
            assert_eq!(result["version"], next);
            assert_eq!(result["bump"], bump);
        }
        let latest = decide(
            &["fix: x"],
            &[
                "v0.2.0",
                "v0.10.0",
                "archive/ci-cache-rust-trial",
                "pre-revamp-2026-12",
                "v9.0.0-rc1",
            ],
            "0.10.0",
        );
        assert_eq!(latest["previous_tag"], "v0.10.0");
        assert_eq!(latest["version"], "0.10.1");
        assert_eq!(latest["tag"], "v0.10.1");
        for subjects in [
            &[][..],
            &["docs: a", "chore: b", "test: c"],
            &["not conventional"],
        ] {
            for tags in [&[][..], &["v0.1.0"]] {
                assert!(decide(subjects, tags, "0.1.0").is_null());
            }
        }
        for (s, tag, previous, file) in [
            ("feat: initial", "archive/old", Value::Null, "0.1.0"),
            ("fix: x", "v0.1.0", json!("v0.1.0"), "0.3.0"),
        ] {
            let result = decide(&[s], &[tag], file);
            assert_eq!(result["previous_tag"], previous);
            assert_eq!(result["version"], file);
            assert_eq!(result["bump"], "pyproject");
        }
    }

    #[test]
    fn notes_include_only_clean_subjects() {
        let commits = [
            (
                "feat: add <script>alert(1)</script> & more",
                "body must never appear",
            ),
            ("fix: repair\n\x1b[31mred\x1b[0m", "CANARY-PERSON-7Q"),
            (
                "refactor!: move store",
                "BREAKING CHANGE: secret footer detail",
            ),
            ("perf: cache reads", ""),
            ("docs: update guide", ""),
        ]
        .map(|(s, b)| Commit {
            subject: s.into(),
            body: b.into(),
        });
        let result = plan(
            "example/careerbrew".into(),
            vec!["v0.1.0".into()],
            Some("0.1.0".into()),
            commits.into(),
        )
        .unwrap();
        assert_eq!(result["notes"],"## careerbrew 0.2.0\n\n### Breaking changes\n\n- refactor!: move store\n\n### Features\n\n- feat: add &lt;script&gt;alert(1)&lt;/script&gt; &amp; more\n\n### Fixes\n\n- fix: repair [31mred[0m\n\n### Performance\n\n- perf: cache reads\n\n### Other changes\n\n- docs: update guide\n\n**Full changelog**: https://github.com/example/careerbrew/compare/v0.1.0...v0.2.0\n");
    }

    #[test]
    fn fallback_jobs_exist_on_push() {
        let jobs: Vec<_> = [
            include_str!("../../../.github/workflows/ci.yml"),
            include_str!("../../../.github/workflows/public-readiness.yml"),
        ]
        .iter()
        .flat_map(|s| s.lines())
        .filter_map(|l| l.strip_prefix("    name:"))
        .map(str::trim)
        .collect();
        for name in DEFAULT_CHECKS {
            // ci.yml names its summary by expression; a push gets the `|| 'local-gate'` fallback.
            let fallback = format!("|| '{name}' }}}}");
            assert!(!name.to_lowercase().contains("macos"));
            assert!(jobs.iter().any(|j| *j == name || j.ends_with(&fallback)));
        }
    }
}
