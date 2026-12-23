//! Repo facts for an Indie bet with no configured metric or live GitHub reader.
use super::{fact, unknown, WINDOW_DAYS};
use crate::json::{self, J};
use careerbrew_career::{py::Re, when};
use careerbrew_day::{splitlines, strip};
use careerbrew_sources::transport::git_read;
use careerbrew_vault::{canon::Canon, helpers::cache_path, json_yaml, transfer::Context};
use chrono::{DateTime, FixedOffset, TimeDelta, Utc};
use std::{
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use super::{has, mget, Pairs};

pub(super) struct Cache {
    pub read_at: String,
    pub pending: Option<(PathBuf, Canon)>,
}

fn gh_installed() -> bool {
    std::env::var_os("PATH").is_some_and(|paths| {
        std::env::split_paths(&paths).any(|path| {
            path.join("gh")
                .metadata()
                .is_ok_and(|info| info.is_file() && info.permissions().mode() & 0o111 != 0)
        })
    })
}

pub(super) fn cache(
    ctx: &Context,
    path: &Path,
    bet: &Pairs,
    id: &str,
    is_github: bool,
    at: DateTime<FixedOffset>,
) -> Option<Cache> {
    let gh = gh_installed();
    if (gh && is_github)
        || ["users_command", "mrr_command", "mrr_stripe"]
            .iter()
            .any(|key| has(bet, key))
    {
        return None;
    }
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
        Canon::Bool(gh),
    ];
    let file = cache_path(&ctx.root, &key).ok()?;
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()?
        .as_secs_f64();
    if file.exists() {
        let entry = ctx.store().read_json(&file, Canon::Null, false).ok()?;
        let fields = super::fields(&entry)?;
        let written = match mget(fields, "at")? {
            Canon::Float(value) => *value,
            Canon::Int(value) => value.to_string().parse().ok()?,
            _ => return None,
        };
        if now - written < 6.0 * 3600.0 {
            let value = super::fields(mget(fields, "value")?)?;
            if ["github", "users", "mrr"].iter().any(|key| has(value, key)) {
                return None;
            }
            return Some(Cache {
                read_at: super::string(value, "read_at")
                    .unwrap_or_default()
                    .to_owned(),
                pending: None,
            });
        }
    }
    let read_at = at
        .with_timezone(&Utc)
        .format("%Y-%m-%dT%H:%M:%S+00:00")
        .to_string();
    let value = Canon::Map(vec![
        (string("github"), Canon::Null),
        (string("users"), Canon::Null),
        (string("mrr"), Canon::Null),
        (string("read_at"), string(&read_at)),
    ]);
    let entry = Canon::Map(vec![
        (string("at"), Canon::Float(now)),
        (string("value"), value),
    ]);
    Some(Cache {
        read_at,
        pending: Some((file, entry)),
    })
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
        no_github: &str,
        origin: Option<&str>,
        red_first: bool,
    ) -> Option<Self> {
        let backend = task_backend(path)?;
        let task_file = read_text(&path.join("TASKS.md"))?;
        let tasks = task_file.as_deref().map(splitlines);
        let (count, open_tasks) = match backend.kind.as_str() {
            "jira" => (unknown("Jira tasks are not counted here"), 0),
            "github-issues" => {
                let repo = backend.repo.as_str();
                let why = if repo.is_empty() || origin == Some(repo) {
                    no_github.to_owned()
                } else {
                    format!("tasks live in {repo}: open it with gh issue list -R {repo} --label tasks.md")
                };
                (unknown(&why), 0)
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
            // This setting can select a red GitHub PR instead of a local task.
            if red_first && !git_read(path, &["remote", "get-url", "origin"])?.is_empty() {
                return None;
            }
            next_task(tasks.as_deref(), active_id)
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
        let reference = if reference.is_empty() {
            "HEAD"
        } else {
            &reference
        };
        let commit = git_read(path, &["log", "-1", "--format=%cI", reference])?;
        let (last_stamp, age) = if commit.is_empty() {
            (J::Null, J::Null)
        } else {
            let date = DateTime::parse_from_rfc3339(&commit).ok()?;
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
            goal: vision(path)?,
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

fn vision(path: &Path) -> Option<Option<J>> {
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
            let goal = prefix.sub(line, "").chars().take(200).collect::<String>();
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
