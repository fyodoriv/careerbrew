//! Local change lessons and the changed-line size of S29 deliveries.

use chrono::NaiveDate;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

pub(super) const NO_ORIGIN: &str = "missing or unreadable GitHub origin";
const INVALID: &str = "incomplete delivery receipt or invalid repository name";
const NO_DIFF: &str = "delivery diff unavailable";

pub(super) fn git(repo: &Path, args: &[&str]) -> Option<String> {
    let mut command = Command::new("git");
    // A hook's repository settings must not redirect the origin or history.
    for (key, _) in std::env::vars_os() {
        if key.to_string_lossy().starts_with("GIT_") {
            command.env_remove(key);
        }
    }
    command
        .current_dir(repo)
        .env("GIT_NO_LAZY_FETCH", "1")
        .env("GIT_NO_REPLACE_OBJECTS", "1")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .args(args);
    let (status, text) =
        careerbrew_sources::transport::quiet_tool(command, Duration::from_secs(30))?;
    status.success().then_some(text)
}

fn generated(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    matches!(
        name,
        "Cargo.lock" | "package-lock.json" | "pnpm-lock.yaml" | "uv.lock" | "yarn.lock"
    ) || name.contains(".generated.")
        || name.ends_with(".snap")
        || path.starts_with("crates/cbcli/tests/common/oracle/") && name.ends_with(".json")
        || path.starts_with("web/visual/__screenshots__/")
        || path.starts_with("xtask/tests/fixtures/capture/") && name.ends_with(".json")
        || matches!(
            path,
            "config/native-routes.txt"
                | "config/python-need.csv"
                | "crates/cbcli/registry/registry.json"
                | "xtask/tests/fixtures/capture/catalog-chain.in"
        )
}

fn changed_lines(numstat: &str) -> Option<u64> {
    let mut total = 0u64;
    for row in numstat.split_terminator('\0') {
        let mut fields = row.splitn(3, '\t');
        let added = fields.next()?;
        let removed = fields.next()?;
        let path = fields.next()?;
        if path.is_empty() {
            return None;
        }
        if generated(path) || (added == "-" && removed == "-") {
            continue;
        }
        total = total
            .checked_add(added.parse().ok()?)?
            .checked_add(removed.parse().ok()?)?;
    }
    Some(total)
}

fn receipt_window(receipt: &Value, since: NaiveDate, through: NaiveDate) -> Option<&[Value]> {
    if receipt["counter"] != "s29"
        || receipt["complete"] != true
        || receipt["from"] != since.to_string()
        || receipt["through"] != through.to_string()
    {
        return None;
    }
    let repos = receipt["repos"].as_array()?;
    let names: Option<BTreeSet<_>> = repos.iter().map(Value::as_str).collect();
    let names = names?;
    if names.is_empty() || repos.len() != names.len() || !names.iter().all(|s| valid_name(s)) {
        return None;
    }
    let changes = receipt["changes"].as_array()?;
    if receipt["merged"].as_u64()? != changes.len() as u64
        || changes.iter().any(|row| {
            !row["repo"]
                .as_str()
                .is_some_and(|name| names.contains(name))
        })
    {
        return None;
    }
    Some(changes)
}

pub(super) fn sha(value: &Value) -> Option<&str> {
    value.as_str().filter(|sha| {
        [40, 64].contains(&sha.len()) && sha.bytes().all(|byte| byte.is_ascii_hexdigit())
    })
}

fn valid_name(name: &str) -> bool {
    let Some((owner, repo)) = name.split_once('/') else {
        return false;
    };
    [owner, repo].iter().all(|part| {
        !matches!(*part, "" | "." | "..")
            && part
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
    })
}

pub(super) fn origin(path: &Path) -> Option<String> {
    if !path.is_absolute() || !path.join(".git").exists() {
        return None;
    }
    let remote = git(path, &["config", "--local", "--get", "remote.origin.url"])?;
    let remote = remote.trim().trim_end_matches('/');
    let slug = remote
        .strip_prefix("https://github.com/")
        .or_else(|| remote.strip_prefix("git@github.com:"))
        .or_else(|| remote.strip_prefix("ssh://git@github.com/"))
        .or_else(|| remote.strip_prefix("ssh://git@github.com:22/"))
        .or_else(|| remote.strip_prefix("ssh://git@ssh.github.com:443/"))?;
    let name = slug.strip_suffix(".git").unwrap_or(slug);
    valid_name(name).then(|| name.to_owned())
}

// One inventory per measurement, shared by the counters and the delivery reader.
#[derive(Default)]
pub(super) struct Checkouts {
    found: BTreeMap<String, PathBuf>,
    pub tooling: Option<PathBuf>,
}

fn discover(root: &Path) -> Option<BTreeMap<String, PathBuf>> {
    use super::{
        rust14::{get, read_yaml},
        rust28b2_indie::{found_repos_with, scan_scope},
    };
    use careerbrew_vault::canon::Canon;
    let settings = read_yaml(root, "settings.yaml")?;
    let setting = |key, default: &str| match get(&settings, key) {
        None => Some(default.to_owned()),
        Some(Canon::Str(text)) => Some(text.clone()),
        _ => None,
    };
    let (roots, want) = scan_scope(
        &setting("indie_roots", "~/apps")?,
        &setting("indie_repos", "")?,
        &std::env::var("HOME").ok()?,
    )?;
    let repos = found_repos_with(&roots, &want, |path| {
        Some(origin(Path::new(path)).unwrap_or_default())
    })?;
    Some(
        repos
            .into_iter()
            .filter(|r| !r.origin.is_empty())
            .map(|r| (r.origin, PathBuf::from(r.path)))
            .collect(),
    )
}

impl Checkouts {
    /// Match historical folders lexically, even if the workspace no longer exists.
    pub(super) fn measured_paths(&self, primary: Option<&Path>) -> Vec<PathBuf> {
        let config = checkouts_config();
        if let Some(paths) = config.as_object() {
            return paths
                .values()
                .filter_map(Value::as_str)
                .map(PathBuf::from)
                .collect();
        }
        self.found
            .values()
            .cloned()
            .chain(primary.map(Path::to_path_buf))
            .chain(
                self.tooling
                    .as_deref()
                    .and_then(Path::parent)
                    .map(Path::to_path_buf),
            )
            .collect()
    }

    pub fn load(root: &Path) -> Self {
        let found = discover(root).unwrap_or_default();
        let override_path = std::env::var_os("CAREERBREW_AGENTBREW_CHECKOUT");
        let checkout = match override_path {
            Some(path) => {
                let path = PathBuf::from(path);
                origin(&path)
                    .filter(|name| name.ends_with("/agentbrew"))
                    .map(|_| path)
            }
            None => found
                .iter()
                .find(|(name, path)| name.ends_with("/agentbrew") && path.ends_with("agentbrew"))
                .map(|(_, path)| path.clone()),
        };
        let tooling = checkout
            .map(|path| path.join("revamp"))
            .filter(|dir| dir.is_dir());
        Self { found, tooling }
    }
}

fn checkout(inventory: &Checkouts, config: &Value, primary: &Path, name: &str) -> Option<PathBuf> {
    if let Some(path) = config.get(name) {
        let path = PathBuf::from(path.as_str()?);
        return (origin(&path).as_deref() == Some(name)).then_some(path);
    }
    if origin(primary).as_deref() == Some(name) {
        return Some(primary.to_owned());
    }
    if let Some(path) = std::env::var_os("CAREERBREW_AGENTBREW_CHECKOUT").map(PathBuf::from) {
        if origin(&path).as_deref() == Some(name) {
            return Some(path);
        }
        if name.ends_with("/agentbrew") {
            return None;
        }
    }
    inventory.found.get(name).cloned()
}

struct Integration<'a> {
    repo: &'a str,
    commit: &'a str,
    parent: &'a str,
    shared: bool,
    deliveries: usize,
}

fn integrations(rows: &[Value]) -> Option<Vec<Integration<'_>>> {
    let mut seen_prs = BTreeSet::new();
    let mut groups: BTreeMap<_, Integration<'_>> = BTreeMap::new();
    for row in rows {
        let repo = row["repo"].as_str()?;
        let pr = row["pr"].as_u64().filter(|n| *n > 0)?;
        let commit = sha(&row["commit"])?;
        let parent = sha(&row["parent"])?;
        let shared = match row.get("shared_commit") {
            None => false,
            Some(value) => value.as_bool()?,
        };
        if !seen_prs.insert((repo, pr)) || commit == parent {
            return None;
        }
        let entry = groups.entry((repo, commit)).or_insert(Integration {
            repo,
            commit,
            parent,
            shared,
            deliveries: 0,
        });
        if entry.parent != parent || entry.shared != shared {
            return None;
        }
        entry.deliveries += 1;
    }
    groups
        .into_values()
        .map(|entry| (entry.shared == (entry.deliveries > 1)).then_some(entry))
        .collect()
}

pub(super) fn delivered(receipt: &Value, since: NaiveDate, through: NaiveDate) -> Option<u64> {
    let rows = receipt_window(receipt, since, through)?;
    integrations(rows)?;
    Some(rows.len() as u64)
}

fn checkouts_config() -> Value {
    std::env::var("CAREERBREW_MEASURE_CHECKOUTS")
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .unwrap_or(Value::Null)
}

const TOPICS: &str = include_str!("change-topics.txt");

pub(super) fn check(topic: &str) -> Option<&'static str> {
    TOPICS.lines().find_map(|line| {
        let (name, rest) = line.split_once('|')?;
        (name == topic).then_some(rest.split_once('|')?.0)
    })
}

fn topic(message: &str) -> Option<&'static str> {
    let words = message
        .split(|c: char| !c.is_alphanumeric())
        .filter(|s| !s.is_empty())
        .map(str::to_ascii_lowercase)
        .collect::<Vec<_>>()
        .join(" ");
    let words = format!(" {words} ");
    TOPICS.lines().find_map(|line| {
        let mut fields = line.split('|');
        let name = fields.next()?;
        (careerbrew_teacher::seams::AI_PATTERNS.contains(&name)
            && fields
                .skip(1)
                .any(|term| words.contains(&format!(" {term} "))))
        .then_some(name)
    })
}

fn local_lesson(repo: &Path, now: i64, kept: &Value) -> Option<(String, &'static str)> {
    let log = git(
        repo,
        &[
            "log",
            "--first-parent",
            "--max-count=100",
            &format!("--since=@{}", now - 7 * 86400),
            &format!("--until=@{now}"),
            "--no-notes",
            "--no-show-signature",
            "--format=%H%x00%B",
            "-z",
            "refs/remotes/origin/main",
            "--",
        ],
    )?;
    let mut fields = log.split('\0');
    while let (Some(commit), Some(message)) = (fields.next(), fields.next()) {
        if kept["taught_changes"]
            .as_array()
            .is_some_and(|seen| seen.iter().any(|id| id == commit))
        {
            continue;
        }
        if let Some(name) = topic(message) {
            return Some((commit.to_owned(), name));
        }
    }
    None
}

pub(super) fn lesson(primary: &Path, root: &Path, kept: &Value) -> Option<(String, &'static str)> {
    let remote = origin(primary)?;
    let owner = remote.strip_suffix("/careerbrew")?;
    let now = careerbrew_teacher::now_utc(root).timestamp();
    if let Some(found) = local_lesson(primary, now, kept) {
        return Some(found);
    }
    let expected = format!("{owner}/agentbrew");
    let candidates = if let Some(path) =
        std::env::var_os("CAREERBREW_AGENTBREW_CHECKOUT").filter(|p| !p.is_empty())
    {
        vec![PathBuf::from(path)]
    } else {
        let settings =
            careerbrew_tutor::read_yaml(root, "settings.yaml", serde_json::json!({})).ok()?;
        let roots = settings["indie_roots"].as_str().unwrap_or("~/apps");
        let (folders, _) =
            super::rust28b2_indie::scan_scope(roots, "", &std::env::var("HOME").ok()?)?;
        folders
            .into_iter()
            .flat_map(|folder| {
                let base = PathBuf::from(folder);
                [base.join("agentbrew"), base.join("tooling/agentbrew"), base]
            })
            .collect()
    };
    let repo = candidates
        .into_iter()
        .find(|path| path.join(".git").exists() && origin(path).as_ref() == Some(&expected))?;
    local_lesson(&repo, now, kept)
}

pub(super) fn median(
    inventory: &Checkouts,
    primary: &Path,
    receipt: &Value,
    since: NaiveDate,
    through: NaiveDate,
) -> Result<f64, &'static str> {
    let rows = receipt_window(receipt, since, through).ok_or(INVALID)?;
    let config = checkouts_config();
    let mut checkouts = BTreeMap::new();
    let mut sizes = Vec::new();
    for Integration {
        repo,
        commit,
        parent,
        ..
    } in integrations(rows).ok_or(INVALID)?
    {
        let path = match checkouts.entry(repo) {
            std::collections::btree_map::Entry::Occupied(entry) => entry.into_mut(),
            std::collections::btree_map::Entry::Vacant(entry) => entry.insert(
                checkout(inventory, &config, primary, repo)
                    .ok_or("missing checkout or mismatched origin")?,
            ),
        };
        let actual_parent = git(path, &["rev-parse", &format!("{commit}^")]).ok_or(NO_DIFF)?;
        if actual_parent.trim() != parent {
            return Err(NO_DIFF);
        }
        let diff = git(
            path,
            &[
                "--attr-source",
                commit,
                "diff",
                "--numstat",
                "-z",
                "--no-renames",
                parent,
                commit,
                "--",
                ".",
                ":(exclude,attr:linguist-generated)",
                ":(exclude,attr:linguist-generated=true)",
            ],
        )
        .ok_or(NO_DIFF)?;
        sizes.push(changed_lines(&diff).ok_or(NO_DIFF)?);
    }
    exact_median(sizes).ok_or(NO_DIFF)
}

/// Match archive PR links to local merge times and fetched pull-request tips.
pub(super) fn pr_updates(
    repo: &Path,
    (first, last): (NaiveDate, NaiveDate),
) -> Option<(String, BTreeMap<u64, Vec<i64>>)> {
    let name = origin(repo)?;
    let start = first.and_hms_opt(0, 0, 0)?.and_utc().timestamp();
    let end = last.and_hms_opt(23, 59, 59)?.and_utc().timestamp();
    let changes = git(
        repo,
        &[
            "log",
            "--no-show-signature",
            "--first-parent",
            "--format=%ct %s",
            &format!("--since-as-filter=@{start}"),
            "origin/main",
            "--",
        ],
    )?;
    let tips = git(
        repo,
        &[
            "for-each-ref",
            "--format=%(committerdate:unix) %(refname)",
            "refs/pull/*/head",
            "refs/remotes/origin/pr/*",
        ],
    )?;
    let number = regex::Regex::new(
        r"^(?:Merge pull request #|refs/pull/|refs/remotes/origin/pr/)(\d+)\b| \(#(\d+)\)$",
    )
    .ok()?;
    let mut updates = BTreeMap::<u64, Vec<i64>>::new();
    for row in changes.lines().chain(tips.lines()) {
        let (stamp, subject) = row.split_once(' ')?;
        if let Some(hit) = number.captures(subject) {
            let at = stamp.parse().ok()?;
            if (start..=end).contains(&at) {
                let id = hit.get(1).or_else(|| hit.get(2))?.as_str().parse().ok()?;
                updates.entry(id).or_default().push(at);
            }
        }
    }
    Some((name, updates))
}

/// The upper date is exclusive. Step reports still start at deployment.
pub(super) fn repair_window(
    today: NaiveDate,
    step: Option<NaiveDate>,
) -> Option<(NaiveDate, NaiveDate)> {
    match step {
        Some(first) => Some((first, today)),
        None => Some((
            today.checked_sub_days(chrono::Days::new(14))?,
            today.checked_sub_days(chrono::Days::new(7))?,
        )),
    }
}

/// Read first-parent integrations and their follow-ups in one local walk.
pub(super) fn bad_merges(repo: &Path, since: NaiveDate, until: NaiveDate, now: i64) -> Option<f64> {
    let start = since.and_hms_opt(0, 0, 0)?.and_utc().timestamp();
    let end = until.and_hms_opt(0, 0, 0)?.and_utc().timestamp();
    if git(repo, &["rev-parse", "--is-shallow-repository"])?.trim() != "false" {
        return None;
    }
    let log = git(
        repo,
        &[
            "log",
            "--first-parent",
            "--no-show-signature",
            "-z",
            "--format=%H %ct%n%B",
            &format!("--since-as-filter=@{start}"),
            "origin/main",
            "--",
        ],
    )?;
    bad_share(&log, start, end, now)
}

fn bad_share(log: &str, start: i64, end: i64, now: i64) -> Option<f64> {
    const WEEK: i64 = 7 * 86400;
    let pr = regex::Regex::new(r" \(#\d+\)$").ok()?;
    let issue = regex::Regex::new(r"#([0-9]+)\b").ok()?;
    let fix = regex::Regex::new(r"^fix(?:\([^)]+\))?!?:").ok()?;
    let revert = regex::Regex::new(r"(?im)^This reverts commit ([0-9a-f]{7,64})\b").ok()?;
    let mut fixes = BTreeMap::new();
    let mut reverts: BTreeMap<&str, i64> = BTreeMap::new();
    let (mut bad, mut total) = (0, 0);
    // Newest first. A follow-up can itself be a change in the denominator.
    for row in log.split_terminator('\0') {
        let (header, body) = row.split_once('\n')?;
        let (sha, stamp) = header.split_once(' ')?;
        let at = stamp.parse::<i64>().ok()?;
        if at > now || at < start {
            continue;
        }
        let mut lines = body.lines().filter(|s| !s.is_empty());
        let subject = lines.next().unwrap_or_default();
        let merge = subject.starts_with("Merge pull request #");
        let title = if merge {
            lines.next().unwrap_or_default()
        } else {
            subject
        };
        let change = merge || pr.is_match(title);
        // The last suffix on a squash is the PR number, not an issue.
        let title = if merge {
            title
        } else {
            pr.find(title).map_or(title, |m| &title[..m.start()])
        };
        let refs: BTreeSet<_> = std::iter::once(title)
            .chain(lines.filter(|line| {
                matches!(
                    line.split_whitespace().next(),
                    Some("Refs" | "Closes" | "Fixes" | "Resolves")
                )
            }))
            .flat_map(|line| issue.find_iter(line).map(|m| m.as_str()))
            .collect();
        if change && at < end && now - at >= WEEK {
            total += 1;
            let in_week = |date: &i64| (at..=at + WEEK).contains(date);
            if refs.iter().any(|id| fixes.get(id).is_some_and(in_week))
                || reverts
                    .iter()
                    .any(|(prefix, date)| sha.starts_with(*prefix) && in_week(date))
            {
                bad += 1;
            }
        }
        if fix.is_match(title) {
            for id in refs {
                fixes.insert(id, at);
            }
        }
        for hit in revert.captures_iter(body) {
            reverts.insert(hit.get(1)?.as_str(), at);
        }
    }
    (total > 0).then(|| 100.0 * f64::from(bad) / f64::from(total))
}

fn exact_median(mut sizes: Vec<u64>) -> Option<f64> {
    sizes.sort_unstable();
    let middle = sizes.len() / 2;
    let upper = *sizes.get(middle)? as f64;
    if sizes.len().is_multiple_of(2) {
        Some((sizes[middle - 1] as f64 + upper) / 2.0)
    } else {
        Some(upper)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn weekly_repairs_use_the_last_full_week_with_follow_up() {
        let today = NaiveDate::from_ymd_opt(2026, 1, 15).unwrap();
        let (first, end) = repair_window(today, None).unwrap();
        assert_eq!(first.to_string(), "2026-01-01");
        assert_eq!(end.to_string(), "2026-01-08");
        assert_eq!(repair_window(today, Some(first)), Some((first, today)));
        let midnight = |day: NaiveDate| day.and_hms_opt(0, 0, 0).unwrap().and_utc().timestamp();
        let start = midnight(first);
        let until = midnight(end);
        let now = midnight(today);
        let log = format!("dddddddd {}\nfeat: six days old (#14)\0cccccccc {}\nfix: repair (#2) (#13)\0bbbbbbbb {}\nfeat: second (#12)\0aaaaaaaa {start}\nfeat: first (#2) (#11)\0",now-6*86400,until,until-1);
        assert_eq!(bad_share(&log, start, until, now), Some(50.0));
        assert_eq!(bad_share(&log, now - 6 * 86400, now, now), None);
    }

    #[test]
    fn repairs_need_a_link_and_seven_days_of_observation() {
        let log = concat!(
            "eeeeeeee 900000\nfix: late (#1) (#15)\0",
            "dddddddd 500000\nfix: repair (#2) (#14)\0",
            "cccccccc 400000\nRevert change\nThis reverts commit bbbbbbbb.\0",
            "bbbbbbbb 300000\nMerge pull request #13\n\nfeat: second (#3)\0",
            "aaaaaaaa 200000\nfeat: first (#12)\nRefs #2\0",
            "99999999 100000\nfeat: good (#1) (#11)\0"
        );
        assert_eq!(bad_share(log, 0, 901000, 910000), Some(200.0 / 3.0));
        assert_eq!(bad_share(log, 400000, 901000, 910000), None);
        assert_eq!(bad_share(log, 0, 150000, 910000), Some(0.0));
    }

    #[test]
    fn generated_churn_does_not_count_towards_change_size() {
        let rows = concat!(
            "10\t2\tsrc/main.rs\0",
            "500\t300\tCargo.lock\0",
            "50\t5\txtask/tests/fixtures/capture/actions-reference.json\0",
            "8\t0\ttests/example with spaces.rs\0",
            "-\t-\tdocs/diagram.png\0",
        );
        assert_eq!(changed_lines(rows), Some(20));
        assert_eq!(changed_lines("12\tgarbled\tsrc/lib.rs\0"), None);
    }

    #[test]
    fn smaller_changes_cannot_clear_the_twenty_percent_size_guard() {
        let baseline = changed_lines("80\t20\tsrc/main.rs\0").unwrap();
        let smaller = changed_lines("70\t9\tsrc/main.rs\0").unwrap();
        let on_limit = changed_lines("70\t10\tsrc/main.rs\0").unwrap();
        assert!(100 * smaller < 80 * baseline);
        assert!(100 * on_limit >= 80 * baseline);
        assert_eq!(exact_median(vec![100, 101]), Some(100.5));
        assert!(80.0 < 0.8 * exact_median(vec![100, 101]).unwrap());
    }

    #[test]
    fn delivery_receipt_keeps_generated_lines_out_and_validates_shared_diffs() {
        let home = tempfile::tempdir().unwrap();
        let repo = home.path();
        let run = |args: &[&str]| {
            let status = Command::new("git")
                .current_dir(repo)
                .args(args)
                .env("GIT_AUTHOR_NAME", "Fixture")
                .env("GIT_AUTHOR_EMAIL", "fixture@example.com")
                .env("GIT_COMMITTER_NAME", "Fixture")
                .env("GIT_COMMITTER_EMAIL", "fixture@example.com")
                .status()
                .unwrap();
            assert!(status.success(), "synthetic Git operation failed");
        };
        run(&["init", "-q", "-b", "main"]);
        run(&[
            "remote",
            "add",
            "origin",
            "https://github.com/example/tool.git",
        ]);
        std::fs::write(
            repo.join(".gitattributes"),
            "generated.txt linguist-generated=true\n",
        )
        .unwrap();
        run(&["add", ".gitattributes"]);
        run(&["commit", "-qm", "initial"]);
        std::fs::write(repo.join("source.txt"), "one\ntwo\nthree\n").unwrap();
        std::fs::write(repo.join("generated.txt"), "generated\n".repeat(40)).unwrap();
        run(&["add", "source.txt", "generated.txt"]);
        run(&["commit", "-qm", "a squash-shaped delivery"]);

        let commit = git(repo, &["rev-parse", "HEAD"]).unwrap();
        let parent = git(repo, &["rev-parse", "HEAD^"]).unwrap();
        let row =
            json!({"repo":"example/tool","pr":17,"commit":commit.trim(),"parent":parent.trim()});
        let day = "2026-01-05".parse().unwrap();
        let mut receipt = json!({"counter":"s29","complete":true,"from":"2026-01-05",
            "through":"2026-01-05","repos":["example/tool"],"merged":1,"changes":[row]});
        assert_eq!(
            median(&Checkouts::default(), repo, &receipt, day, day).ok(),
            Some(3.0)
        );
        let mut unreadable = receipt.clone();
        unreadable["complete"] = json!(false);
        unreadable["reason"] = json!("unreadable");
        unreadable["changes"] = json!([]);
        assert_eq!(
            median(&Checkouts::default(), repo, &unreadable, day, day).ok(),
            None
        );

        let mut second = receipt["changes"][0].clone();
        second["pr"] = json!(18);
        receipt["changes"].as_array_mut().unwrap().push(second);
        receipt["merged"] = json!(2);
        assert_eq!(
            median(&Checkouts::default(), repo, &receipt, day, day).ok(),
            None
        );

        receipt["changes"][0]["shared_commit"] = json!(true);
        assert_eq!(
            median(&Checkouts::default(), repo, &receipt, day, day).ok(),
            None
        );
        receipt["changes"][1]["shared_commit"] = json!(true);
        assert_eq!(
            integrations(receipt["changes"].as_array().unwrap())
                .unwrap()
                .len(),
            1
        );
        assert_eq!(
            median(&Checkouts::default(), repo, &receipt, day, day).ok(),
            Some(3.0)
        );
        receipt["changes"][1]["parent"] = json!("1".repeat(40));
        assert_eq!(
            median(&Checkouts::default(), repo, &receipt, day, day).ok(),
            None
        );

        receipt["changes"].as_array_mut().unwrap().pop();
        receipt["merged"] = json!(1);
        assert_eq!(
            median(&Checkouts::default(), repo, &receipt, day, day).ok(),
            None
        );
    }
}
