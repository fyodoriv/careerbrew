//! Local checkout facts and cached Indie provider reads.
use super::{fact, unknown, WINDOW_DAYS};
use crate::json::{self, J};
use careerbrew_career::{py::Re, when};
use careerbrew_day::{splitlines, strip};
use careerbrew_sources::transport::{git_read, read_tool, secret, Transport};
use careerbrew_vault::{canon::Canon, helpers::cache_path, json_yaml, transfer::Context};
use chrono::{DateTime, FixedOffset, TimeDelta, Utc};
use serde_json::Value;
use std::{
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use super::{has, mget, Pairs};

pub(super) struct Cache {
    pub read_at: String,
    pub stripe_failed: bool,
    pub github: Option<Value>,
    pub pending: Option<Pending>,
}

pub(super) struct Pending {
    pub path: PathBuf,
    pub entry: Canon,
    pub samples: Vec<Canon>,
}

fn gh_path() -> Option<PathBuf> {
    std::env::split_paths(&std::env::var_os("PATH")?).find_map(|path| {
        let gh = path.join("gh");
        gh.metadata()
            .is_ok_and(|info| info.is_file() && info.permissions().mode() & 0o111 != 0)
            .then_some(gh)
    })
}

const QUERY: &str = r#"query($owner:String!,$name:String!){repository(owner:$owner,name:$name){visibility isArchived stargazerCount
owner{login} licenseInfo{spdxId} defaultBranchRef{name target{... on Commit{statusCheckRollup{state}}}}
languages(first:20,orderBy:{field:SIZE,direction:DESC}){totalSize edges{size node{name}}}
latestRelease{tagName publishedAt} pullRequests(states:OPEN){totalCount}
issues(states:OPEN,first:50,orderBy:{field:CREATED_AT,direction:DESC}){totalCount nodes{author{login}}}
taskIssues:issues(states:OPEN,labels:["tasks.md"]){totalCount}
workflows:object(expression:"HEAD:.github/workflows"){... on Tree{entries{name}}}}}"#;

fn github(gh: &Path, repo: &str) -> Option<Value> {
    let (owner, name) = repo.split_once('/')?;
    let mut tool = Command::new(gh);
    tool.args([
        "api",
        "graphql",
        "-F",
        &format!("owner={owner}"),
        "-F",
        &format!("name={name}"),
        "-f",
        &format!("query={QUERY}"),
    ]);
    let data: Value = serde_json::from_str(&read_tool(tool, Duration::from_secs(60))?).ok()?;
    let repo = &data["data"]["repository"];
    (!repo.as_object()?.is_empty()).then(|| repo.clone())
}

fn run_number(path: &Path, command: &str) -> Option<f64> {
    if path.as_os_str().is_empty() {
        return None;
    }
    let argv = careerbrew_voice::shlex::split(command).ok()?;
    let (program, args) = argv.split_first()?;
    let mut tool = Command::new(program);
    tool.current_dir(path).args(args);
    // A user-configured command can have effects of its own.
    careerbrew_vault::write_mark::mark();
    let output = read_tool(tool, Duration::from_secs(120))?;
    let lines = splitlines(&output);
    let number = lines
        .iter()
        .map(|line| strip(line))
        .rfind(|line| !line.is_empty())?;
    let digits = number.strip_prefix('-').unwrap_or(number);
    let decimal = |part: &str| !part.is_empty() && part.bytes().all(|digit| digit.is_ascii_digit());
    if !digits.split_once('.').map_or_else(
        || decimal(digits),
        |(whole, fraction)| decimal(whole) && decimal(fraction),
    ) {
        return None;
    }
    let value: f64 = number.parse().ok()?;
    value.is_finite().then_some(value)
}

const STRIPE_HOST: &str = "api.stripe.com";
const STRIPE_API: &str = "https://api.stripe.com/v1/subscriptions?status=active&limit=100";

fn stripe_mrr(transport: &Transport, reference: &str) -> Option<f64> {
    let allowed = careerbrew_sources::allowed_hosts().ok()?;
    careerbrew_sources::http::check_host(STRIPE_HOST, allowed.as_deref()).ok()?;
    let headers = [(
        "Authorization",
        format!("Bearer {}", secret(reference).ok()?),
    )];
    let mut url = STRIPE_API.to_owned();
    let mut total = 0.0;
    for _ in 0..20 {
        let page = transport
            .within(Duration::from_secs(30))
            .get_json(&url, &headers, allowed.as_deref())
            .ok()?;
        let subscriptions = page["data"].as_array()?;
        for subscription in subscriptions {
            if let Some(items) = subscription["items"]["data"].as_array() {
                for item in items {
                    let price = &item["price"];
                    let recurring = &price["recurring"];
                    let months = match recurring["interval"].as_str() {
                        Some("day") => 365.0 / 12.0,
                        Some("week") => 52.0 / 12.0,
                        Some("month") => 1.0,
                        Some("year") => 1.0 / 12.0,
                        _ => 0.0,
                    };
                    let periods = recurring["interval_count"].as_i64().unwrap_or(1).max(1);
                    let cents = price["unit_amount"].as_f64().unwrap_or_default();
                    let quantity = item["quantity"]
                        .as_i64()
                        .filter(|count| *count != 0)
                        .unwrap_or(1);
                    total += cents * quantity as f64 * (months / periods as f64) / 100.0;
                }
            }
        }
        if page["has_more"] != true {
            return total
                .is_finite()
                .then(|| careerbrew_projects::python_round(total, 2));
        }
        let after = subscriptions.last()?["id"].as_str()?;
        if after.is_empty()
            || !after
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
        {
            return None;
        }
        url = format!("{STRIPE_API}&starting_after={after}");
    }
    None
}

pub(super) fn cache(
    ctx: &Context,
    path: &Path,
    bet: &Pairs,
    id: &str,
    repo: Option<&str>,
    refresh: bool,
) -> Option<Cache> {
    let gh = gh_path();
    let string = |s: &str| Canon::Str(s.into());
    let saved = |key| mget(bet, key).cloned().unwrap_or_else(|| string(""));
    let key = [
        string("indie-dashboard"),
        Canon::Int(1.into()),
        string(id),
        saved("origin"),
        saved("path"),
        Canon::Str(git_read(path, &["rev-parse", "HEAD"])?),
        saved("users_command"),
        saved("mrr_command"),
        saved("mrr_stripe"),
        Canon::Bool(gh.is_some()),
    ];
    let file = cache_path(&ctx.root, &key).ok()?;
    let clock = || {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .ok()
            .map(|d| d.as_secs_f64())
    };
    let now = clock()?;
    if !refresh && file.exists() {
        let entry = ctx.store().read_json(&file, Canon::Null, false).ok()?;
        let fields = super::fields(&entry)?;
        let timestamp = |name| match mget(fields, name)? {
            Canon::Float(value) => Some(*value),
            Canon::Int(value) => value.to_string().parse().ok(),
            _ => None,
        };
        let stripe_failed = matches!(mget(fields, "stripe_failed"), Some(Canon::Bool(true)));
        let fresh = if stripe_failed {
            // Older failed entries have no retry time. Retry those immediately.
            timestamp("stripe_failed_at").is_some_and(|at| (0.0..300.0).contains(&(now - at)))
        } else {
            now - timestamp("at")? < 6.0 * 3600.0
        };
        if fresh {
            let value = super::fields(mget(fields, "value")?)?;
            let github = match mget(value, "github") {
                Some(Canon::Map(pairs)) if !pairs.is_empty() => {
                    Some(careerbrew_setup::value::from_canon(mget(value, "github")?))
                }
                Some(Canon::Null | Canon::Map(_)) | None => None,
                _ => return None,
            };
            return Some(Cache {
                stripe_failed,
                read_at: super::string(value, "read_at")
                    .unwrap_or_default()
                    .to_owned(),
                github,
                pending: None,
            });
        }
    }
    let setting = |key| match mget(bet, key) {
        None | Some(Canon::Null) => Some(""),
        Some(Canon::Str(value)) => Some(value.as_str()),
        _ => None,
    };
    let users_command = setting("users_command")?;
    let mrr_command = setting("mrr_command")?;
    let stripe = setting("mrr_stripe")?;
    let transport = Transport::from_env();
    if !stripe.is_empty() && transport.requires_proxy_handoff() {
        super::PROXY_STOP.set(true);
        return None;
    }
    // Only repository reads interpret an empty checkout as ".".
    let cwd = Path::new(setting("path")?);
    let users = run_number(cwd, users_command);
    let (mrr, source) = if stripe.is_empty() {
        (run_number(cwd, mrr_command), "command")
    } else {
        (stripe_mrr(&transport, stripe), "stripe")
    };
    let stripe_failed = !stripe.is_empty() && mrr.is_none();
    let sampled = [("users", users, "command"), ("mrr", mrr, source)];
    let github = gh
        .as_deref()
        .zip(repo)
        .and_then(|(gh, repo)| github(gh, repo));
    let read_at = crate::token::local_now(ctx)
        .with_timezone(&Utc)
        .format("%Y-%m-%dT%H:%M:%S+00:00")
        .to_string();
    let samples = sampled
        .iter()
        .filter_map(|(field, value, source)| {
            Some(Canon::Map(vec![
                (string("bet"), string(id)),
                (string("field"), string(field)),
                (string("value"), Canon::Float((*value)?)),
                (string("source"), string(source)),
                (string("at"), string(&read_at)),
            ]))
        })
        .collect();
    // Only fresh readings become samples. Retain the last revenue in the
    // cache and retry Stripe even if the last success was under six hours ago.
    let (at, cached_mrr) = if stripe_failed && file.exists() {
        let old = ctx.store().read_json(&file, Canon::Null, false).ok()?;
        let fields = super::fields(&old)?;
        let value = super::fields(mget(fields, "value")?)?;
        (
            mget(fields, "at")?.clone(),
            mget(value, "mrr").cloned().unwrap_or(Canon::Null),
        )
    } else {
        (
            Canon::Float(if stripe_failed { 0.0 } else { now }),
            mrr.map_or(Canon::Null, Canon::Float),
        )
    };
    let value = Canon::Map(vec![
        (
            string("github"),
            github
                .as_ref()
                .map_or(Canon::Null, careerbrew_setup::value::to_canon),
        ),
        (
            string("users"),
            sampled[0].1.map_or(Canon::Null, Canon::Float),
        ),
        (string("mrr"), cached_mrr),
        (string("read_at"), string(&read_at)),
    ]);
    let mut fields = vec![(string("at"), at), (string("value"), value)];
    if stripe_failed {
        fields.push((string("stripe_failed"), Canon::Bool(true)));
        fields.push((string("stripe_failed_at"), Canon::Float(clock()?)));
    }
    Some(Cache {
        stripe_failed,
        read_at,
        github,
        pending: Some(Pending {
            path: file,
            entry: Canon::Map(fields),
            samples,
        }),
    })
}

const RED_PR_QUERY: &str = r#"query($filter: String!) {
  search(type: ISSUE, first: 10, query: $filter) {
    nodes { ... on PullRequest { number state viewerDidAuthor repository { nameWithOwner }
      commits(last: 1) { nodes { commit { statusCheckRollup { state } } } }
    } }
  }
}"#;

pub(super) fn red_pull_request(ctx: &Context, path: &Path) -> Option<Option<i64>> {
    if task_backend(path)?.kind != "tasks-md" {
        return Some(None);
    }
    let origin = git_read(path, &["remote", "get-url", "origin"])?;
    let slug = Re::new(
        r"^(?:https://github\.com/|git@github\.com:|ssh://git@github\.com/)([a-zA-Z0-9-]+/[a-zA-Z0-9_.-]+)/?$",
        false,
    );
    let Some(parts) = slug.captures(&origin) else {
        return Some(None);
    };
    let repo = parts.first()?.as_deref()?;
    // The shared pattern engine has no lazy match: drop one `.git` here.
    let repo = repo
        .strip_suffix(".git")
        .filter(|rest| !rest.ends_with('/'))
        .unwrap_or(repo);
    let policy = careerbrew_setup::plugins::effective_policy().ok()?;
    match &policy["allowed_connectors"] {
        Value::Array(kinds) if !kinds.iter().any(|kind| kind == "github") => return Some(None),
        Value::Array(_) | Value::Null => {}
        _ => return None,
    }
    let sources = careerbrew_day::loader::evidence_source_rows(ctx)?;
    let Some(source) = sources.iter().find(|row| {
        super::string(row, "kind") == Some("github")
            && super::string(row, "api")
                .filter(|url| !url.is_empty())
                .unwrap_or("https://api.github.com")
                .trim_end_matches('/')
                == "https://api.github.com"
    }) else {
        return Some(None);
    };
    let allowed = careerbrew_sources::allowed_hosts().ok()?;
    let transport = Transport::from_env();
    // Only the proxy that applies to GitHub over https counts.
    if transport.urllib_cannot_reach("api.github.com:443") {
        super::PROXY_STOP.set(true);
        return None;
    }
    let read = || {
        let token = secret(super::string(source, "token")?).ok()?;
        let result = transport.within(Duration::from_secs(5)).post_json_as_urllib(
            "https://api.github.com/graphql",
            &[("Authorization", format!("Bearer {token}"))],
            &serde_json::json!({
                "query": RED_PR_QUERY,
                "variables": { "filter": format!("repo:{repo} is:pr is:open author:@me status:failure sort:created-asc") },
            }),
            allowed.as_deref(),
        ).ok()?;
        if !result["errors"].is_null() {
            return None;
        }
        for pr in result["data"]["search"]["nodes"].as_array()? {
            if pr["state"].as_str()? != "OPEN"
                || pr["viewerDidAuthor"] != true
                || !pr["repository"]["nameWithOwner"]
                    .as_str()?
                    .eq_ignore_ascii_case(repo)
            {
                continue;
            }
            let Some(last) = pr["commits"]["nodes"].as_array()?.last() else {
                continue;
            };
            if matches!(
                last["commit"]["statusCheckRollup"]["state"].as_str(),
                Some("FAILURE" | "ERROR")
            ) {
                if let Some(number) = pr["number"].as_i64().filter(|number| *number > 0) {
                    return Some(number);
                }
            }
        }
        None
    };
    Some(read())
}

pub(super) struct Facts {
    pub license: Option<&'static str>,
    pub workflow: bool,
    pub rust: bool,
    pub tasks: J,
    pub open_tasks: i64,
    pub goal: Option<J>,
    pub next: J,
    pub last_commit: J,
    pub outcomes: i64,
}

impl Facts {
    pub(super) fn read(
        path: &Path,
        at: DateTime<FixedOffset>,
        zone: Option<chrono_tz::Tz>,
        active_id: &str,
        github: super::github::Repo<'_>,
        red: Option<i64>,
        terms: &[String],
    ) -> Option<Self> {
        let backend = task_backend(path)?;
        let task_file = read_text(&path.join("TASKS.md"))?;
        let tasks = task_file.as_deref().map(splitlines);
        let (count, open_tasks) = match backend.kind.as_str() {
            "jira" => (unknown("Jira tasks are not counted here"), 0),
            "github-issues" => {
                let repo = backend.repo.as_str();
                let why = if repo.is_empty() || github.slug == Some(repo) {
                    github.why.to_owned()
                } else {
                    format!("tasks live in {repo}: open it with gh issue list -R {repo} --label tasks.md")
                };
                if repo.is_empty() || github.slug == Some(repo) {
                    (
                        fact(
                            github.task_count.map_or(J::Null, J::Int),
                            "gh (tasks.md label)",
                            &why,
                            vec![],
                        ),
                        github.task_count.unwrap_or_default(),
                    )
                } else {
                    (unknown(&why), 0)
                }
            }
            _ => match task_file {
                Some(value) => {
                    let number = regex::Regex::new(r"(?m)^[\s\x1c-\x1f]*- \[ \] ")
                        .expect("task checkbox pattern")
                        .find_iter(&value)
                        .count()
                        .try_into()
                        .ok()?;
                    (fact(J::Int(number), "TASKS.md", "", vec![]), number)
                }
                None => (unknown("no TASKS.md: add the first task"), 0),
            },
        };
        let next = if backend.kind == "tasks-md" {
            red.map_or_else(
                || next_task(tasks.as_deref(), active_id),
                |number| {
                    json::obj(vec![
                        ("kind", json::s("red_pr")),
                        ("number", J::Int(number)),
                        ("do", json::s(format!("fix failing checks on PR #{number}"))),
                    ])
                },
            )
        } else {
            action(
                "task",
                &format!(
                    "the top open issue with the tasks.md label ({})",
                    backend.kind
                ),
            )
        };
        let reference = git_read(
            path,
            &["symbolic-ref", "--short", "refs/remotes/origin/HEAD"],
        )?;
        let reference = if !reference.is_empty() {
            reference.as_str()
        } else if !git_read(
            path,
            &["show-ref", "--verify", "--hash", "refs/remotes/origin/main"],
        )?
        .is_empty()
        {
            "refs/remotes/origin/main"
        } else {
            "HEAD"
        };
        let commit = git_read(path, &["log", "-1", "--format=%cI", reference])?;
        let (last_stamp, age) = if commit.is_empty() {
            (J::Null, J::Null)
        } else {
            let date = careerbrew_vault::clock::aware_at(&commit)?;
            let seconds = at.signed_duration_since(date).num_seconds();
            (json::s(commit), J::Int(seconds.div_euclid(86_400)))
        };
        let naive = at
            .naive_local()
            .checked_sub_signed(TimeDelta::days(WINDOW_DAYS))?;
        let since = match zone {
            Some(zone) => when::attach(naive, zone),
            None => naive.and_local_timezone(*at.offset()).single()?,
        };
        let since_arg = format!("--since={}", since.to_rfc3339());
        let log = git_read(
            path,
            &[
                "log",
                "--first-parent",
                reference,
                &since_arg,
                "--format=%cI%x09%s",
            ],
        )?;
        let outcome = Re::new(r"^(feat|fix|perf)(\([^)]*\))?!?:", false);
        let outcomes = splitlines(&log)
            .iter()
            .filter_map(|line| line.split_once('\t'))
            .filter(|(_, subject)| outcome.search(subject))
            .count()
            .try_into()
            .ok()?;
        Some(Self {
            license: license(path),
            workflow: path.join(".github/workflows").is_dir(),
            rust: path.join("Cargo.toml").is_file(),
            tasks: fact(
                json::s(backend.kind),
                &backend.declared,
                "",
                vec![("open", count)],
            ),
            open_tasks,
            goal: vision(path, terms)?,
            next,
            last_commit: fact(last_stamp, "git", "no commits", vec![("days", age)]),
            outcomes,
        })
    }
}

fn license(path: &Path) -> Option<&'static str> {
    let bytes = ["LICENSE", "LICENSE.md", "LICENSE.txt", "COPYING", "LICENCE"]
        .iter()
        .find_map(|name| std::fs::read(path.join(name)).ok())?;
    let text = String::from_utf8_lossy(&bytes)
        .chars()
        .take(4000)
        .collect::<String>()
        .to_lowercase();
    Some(
        [
            ("mit license", "MIT"),
            ("apache license", "Apache-2.0"),
            ("gnu affero general public license", "AGPL-3.0"),
            ("gnu lesser general public license", "LGPL-3.0"),
            ("gnu general public license", "GPL-3.0"),
            ("mozilla public license", "MPL-2.0"),
            ("bsd 3-clause", "BSD-3-Clause"),
            ("bsd 2-clause", "BSD-2-Clause"),
            ("isc license", "ISC"),
            ("the unlicense", "Unlicense"),
        ]
        .into_iter()
        .find_map(|(needle, spdx)| text.contains(needle).then_some(spdx))
        .unwrap_or("other"),
    )
}

fn read_text(path: &Path) -> Option<Option<String>> {
    match std::fs::read_to_string(path) {
        Ok(text) => Some(Some(text.replace("\r\n", "\n").replace('\r', "\n"))),
        Err(error) if error.kind() == std::io::ErrorKind::InvalidData => None,
        Err(_) => Some(None),
    }
}

fn vision(path: &Path, terms: &[String]) -> Option<Option<J>> {
    let heading = Re::new(r"goal|north star|next|mission|vision", true);
    let prefix = Re::new(r"^[-*>\d.)\s]+", false);
    for name in [
        "VISION.md",
        "docs/VISION.md",
        "ROADMAP.md",
        "docs/ROADMAP.md",
    ] {
        let Some(value) = read_text(&path.join(name))? else {
            continue;
        };
        let lines = splitlines(&value);
        let start = lines
            .iter()
            .enumerate()
            .skip(1)
            .find(|(_, line)| {
                let line = strip(line);
                line.starts_with('#') && heading.search(line)
            })
            .map_or(0, |(index, _)| index);
        if let Some(line) = lines[start..].iter().map(|line| strip(line)).find(|line| {
            !line.is_empty()
                && !["#", "<!--", "---", "|", "```"]
                    .iter()
                    .any(|prefix| line.starts_with(prefix))
        }) {
            let goal = careerbrew_policy::outputs::cut(&prefix.sub(line, ""), 200, terms);
            return Some(Some(fact(json::s(goal), name, "", vec![])));
        }
    }
    Some(None)
}

struct Backend {
    kind: String,
    declared: String,
    repo: String,
}

fn task_backend(path: &Path) -> Option<Backend> {
    let backend = |row: &Canon, key: &str| {
        super::string(super::fields(row)?, key)
            .filter(|kind| ["tasks-md", "github-issues", "jira"].contains(kind))
            .map(str::to_owned)
    };
    for name in ["Agentfile.yaml", ".agents/tasks.config.yaml"] {
        let Some(row) =
            read_text(&path.join(name))?.and_then(|text| json_yaml::yaml_read(&text).ok())
        else {
            continue;
        };
        if let Some(kind) = backend(&row, "task_backend") {
            let repo = super::string(super::fields(&row)?, "repo").unwrap_or_default();
            return Some(Backend {
                kind,
                declared: name.into(),
                repo: repo.into(),
            });
        }
    }
    if let Some(row) =
        read_text(&path.join(".tasksmd.json"))?.and_then(|text| json_yaml::json_read(&text).ok())
    {
        let fields = super::fields(&row);
        let key = if fields.is_some_and(|fields| has(fields, "task_backend")) {
            "task_backend"
        } else {
            "backend"
        };
        if let Some(kind) = backend(&row, key) {
            return Some(Backend {
                kind,
                declared: ".tasksmd.json".into(),
                repo: String::new(),
            });
        }
    }
    let declared = if path.join("TASKS.md").is_file() {
        "TASKS.md"
    } else {
        "default"
    };
    Some(Backend {
        kind: "tasks-md".into(),
        declared: declared.into(),
        repo: String::new(),
    })
}

fn action(kind: &str, text: &str) -> J {
    json::obj(vec![("kind", json::s(kind)), ("do", json::s(text))])
}

#[cfg(test)]
mod backend_tests {
    use super::task_backend;

    #[test]
    fn the_task_backend_follows_the_agentbrew_order() {
        let repo = tempfile::tempdir().unwrap();
        for (file, text, kind, declared) in [
            ("README.md", "# Work\n", "tasks-md", "default"),
            ("TASKS.md", "# Tasks\n", "tasks-md", "TASKS.md"),
            (
                ".tasksmd.json",
                "{\"backend\": \"jira\"}",
                "jira",
                ".tasksmd.json",
            ),
            (
                "Agentfile.yaml",
                "task_backend: github-issues\n",
                "github-issues",
                "Agentfile.yaml",
            ),
        ] {
            std::fs::write(repo.path().join(file), text).unwrap();
            let found = task_backend(repo.path()).unwrap();
            assert_eq!((&*found.kind, &*found.declared), (kind, declared), "{file}");
        }
    }
}

#[derive(Default)]
struct Task {
    line: usize,
    id: String,
    priority: String,
    bet: Option<String>,
    blocked: bool,
}

impl Task {
    fn action(self) -> J {
        let name = if self.id.is_empty() {
            format!("at line {}", self.line)
        } else {
            self.id.clone()
        };
        json::obj(vec![
            ("kind", json::s("task")),
            ("id", json::s(self.id)),
            ("priority", json::s(self.priority)),
            ("line", J::Int(self.line as i64)),
            ("do", json::s(format!("deliver task {name} in TASKS.md"))),
        ])
    }
}

fn next_task(lines: Option<&[String]>, active_id: &str) -> J {
    let Some(lines) = lines else {
        return action(
            "plan",
            "no TASKS.md: add the first task for this bet, with its hypothesis and measurement",
        );
    };
    let priority_heading = Re::new(r"^## (P[0-9])\b", false);
    let open_task = Re::new(r"^- \[ \] .+$", false);
    let task_id = Re::new(r"^\s+- \*\*ID\*\*: (\S+)", false);
    let bet_id = Re::new(r"^\s+- \*\*Bet\*\*:\s+(\S+)\s*$", false);
    let blocked = Re::new(r"^\s+- \*\*Blocked( by)?\*\*:", false);
    let mut task = None::<Task>;
    let mut first = None;
    let mut priority = String::new();
    for (index, line) in lines
        .iter()
        .map(String::as_str)
        .chain(["- [ ] end"])
        .enumerate()
    {
        if let Some(mut found) = priority_heading.captures(line) {
            priority = found.pop().flatten().unwrap_or_default();
        }
        if line.starts_with("- ") || line.starts_with('#') {
            if let Some(done) = task.take().filter(|task| !task.blocked) {
                if done.bet.as_deref() == Some(active_id) {
                    return done.action();
                }
                first.get_or_insert(done);
            }
            if open_task.search(line) {
                task = Some(Task {
                    line: index + 1,
                    priority: priority.clone(),
                    ..Task::default()
                });
            }
        } else if let Some(task) = task.as_mut().filter(|_| line.starts_with("  ")) {
            if let Some(mut found) = task_id.captures(line) {
                task.id = found.pop().flatten().unwrap_or_default();
            }
            if let Some(mut found) = bet_id.captures(line) {
                task.bet = found.pop().flatten();
            }
            if blocked.search(line) {
                task.blocked = true;
            }
        }
    }
    first.map_or_else(
        || {
            action(
                "plan",
                "no open unblocked task: add the next task for this bet, or pause the bet",
            )
        },
        Task::action,
    )
}

#[test]
fn local_goal_masks_a_split_term_but_license_detection_uses_raw_text() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path();
    let prefix = "q".repeat(195);
    std::fs::write(path.join("VISION.md"), format!("- {prefix} Zorblatt")).unwrap();
    std::fs::write(path.join("LICENSE"), "MIT License").unwrap();
    assert_eq!(license(path), Some("MIT"));
    // Intentional difference from Python at the 200 character boundary.
    assert_eq!(
        vision(path, &["Zorblatt".into(), "MIT License".into()]),
        Some(Some(fact(
            json::s(format!("{prefix} [RED")),
            "VISION.md",
            "",
            vec![]
        )))
    );
}
