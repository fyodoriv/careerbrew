//! List unfinished work without printing diffs or changing branches.
use std::{
    collections::{HashMap, HashSet},
    env,
    process::{Command, Stdio},
};

fn read(tool: &str, args: &[&str]) -> Option<String> {
    let out = Command::new(tool)
        .args(args)
        .stdin(Stdio::null())
        .output()
        .ok()?;
    out.status.success().then(|| {
        String::from_utf8_lossy(&out.stdout)
            .trim_end_matches('\n')
            .to_string()
    })
}

fn git(args: &[&str]) -> Option<String> {
    read("git", args)
}

fn rev(name: &str) -> Option<String> {
    git(&["rev-parse", "-q", "--verify", name])
}

fn patches(args: &[&str]) -> HashSet<String> {
    let Ok(mut git) = Command::new("git")
        .args(args)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
    else {
        return HashSet::new();
    };
    let out = Command::new("git")
        .args(["patch-id", "--stable"])
        .stdin(git.stdout.take().unwrap())
        .output();
    if !git.wait().is_ok_and(|s| s.success()) {
        return HashSet::new();
    }
    let Some(out) = out.ok().filter(|o| o.status.success()) else {
        return HashSet::new();
    };
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|s| s.split_whitespace().next().map(str::to_owned))
        .collect()
}

fn trim(line: &str) -> &str {
    line.trim_matches([' ', '\t'])
}

fn added_share(fork: &str, branch: &str, base: &str) -> Option<usize> {
    let diff = git(&["diff", "--no-color", "-U0", fork, branch])?;
    let mut file = None;
    let mut wanted: HashMap<&str, HashMap<&str, usize>> = HashMap::new();
    let mut total = 0;
    for line in diff.lines() {
        if line.starts_with("+++ ") {
            file = line.strip_prefix("+++ b/");
            continue;
        }
        if let (Some(path), Some(added)) = (
            file,
            line.strip_prefix('+').map(trim).filter(|s| !s.is_empty()),
        ) {
            *wanted.entry(path).or_default().entry(added).or_default() += 1;
            total += 1;
        }
    }
    if total == 0 {
        return None;
    }
    let mut hits = 0;
    for (path, counts) in wanted {
        let mut gained = HashMap::<String, isize>::new();
        for (rev, sign) in [(fork, -1), (base, 1)] {
            for line in git(&["show", &format!("{rev}:{path}")])
                .unwrap_or_default()
                .lines()
                .map(trim)
            {
                if counts.contains_key(line) {
                    *gained.entry(line.to_owned()).or_default() += sign;
                }
            }
        }
        for (line, n) in counts {
            hits += n.min(gained.get(line).copied().unwrap_or_default().max(0) as usize);
        }
    }
    Some(hits * 100 / total)
}

struct Base {
    name: String,
    target: String,
    merged: HashSet<String>,
    changes: HashSet<String>,
    threshold: usize,
}

impl Base {
    fn contains(&self, branch: &str, fork: &str) -> bool {
        if rev(branch).is_some_and(|s| self.merged.contains(&s)) {
            return true;
        }
        if !patches(&["diff", fork, branch]).is_disjoint(&self.changes)
            && patches(&["diff", branch, fork]).is_disjoint(&self.changes)
        {
            return true;
        }
        git(&["merge-tree", "--write-tree", &self.target, branch])
            .is_some_and(|s| Some(s) == rev(&format!("{}^{{tree}}", self.target)))
    }

    fn branches(&self, report: &mut Report) {
        let mut listed = HashSet::new();
        for (remote, folder) in [(false, "refs/heads/"), (true, "refs/remotes/origin/")] {
            for branch in git(&["for-each-ref", "--format=%(refname:short)", folder])
                .unwrap_or_default()
                .lines()
            {
                let name = if remote {
                    branch.strip_prefix("origin/").unwrap_or(branch)
                } else {
                    branch
                };
                if remote
                    && (name == self.name
                        || name == "HEAD"
                        || branch == "origin"
                        || listed.contains(name))
                {
                    continue;
                }
                let upstream = format!("origin/{name}");
                let unpushed = !remote && rev(&upstream).is_some();
                let against = if unpushed { &upstream } else { &self.target };
                let Some(n) = git(&["rev-list", "--count", &format!("{against}..{branch}")]) else {
                    continue;
                };
                if n == "0" {
                    continue;
                }
                if rev(&format!("refs/tags/archive/{name}^{{commit}}"))
                    .is_some_and(|s| Some(s) == rev(branch))
                {
                    println!("(retired: branch {name} matches tag archive/{name}; a new commit lists it again)");
                    listed.insert(name.to_owned());
                    continue;
                }
                let fork = git(&["merge-base", &self.target, branch]);
                if fork.as_ref().is_some_and(|f| self.contains(branch, f)) {
                    continue;
                }
                let pct = fork
                    .filter(|_| !unpushed)
                    .and_then(|f| added_share(&f, branch, &self.target));
                let base = &self.name;
                let state = if let Some(pct) = pct.filter(|p| *p >= self.threshold) {
                    format!("likely landed ({pct}% of its added lines are on {base}): look, then delete the branch")
                } else if unpushed {
                    format!("{n} unpushed commit(s)")
                } else if remote {
                    format!("{n} commit(s) not in {base}")
                } else {
                    format!("{n} commit(s) not in {base}, never pushed (if its work landed elsewhere, retire it: git tag archive/{name} {name})")
                };
                report.item(format!("branch {name}: {state}"));
                listed.insert(name.to_owned());
            }
        }
    }
}

#[derive(Default)]
struct Report {
    found: bool,
}
impl Report {
    fn item(&mut self, text: String) {
        println!("- {text}");
        self.found = true;
    }
}

fn main() {
    let mut report = Report::default();
    let name = env::var("BASE_BRANCH")
        .ok()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "main".into());
    let status = git(&["status", "--porcelain"]).unwrap_or_default();
    if !status.is_empty() {
        let current = git(&["branch", "--show-current"]).unwrap_or_default();
        report.item(format!(
            "uncommitted changes on {current}: {} file(s)",
            status.lines().count()
        ));
    }
    git(&["fetch", "-q", "origin"]);
    let mut target = format!("origin/{name}");
    if rev(&target).is_none() {
        target.clone_from(&name);
    }
    let signed_in = read("gh", &["auth", "status"]).is_some();
    let mut merged = HashSet::new();
    if signed_in {
        merged.extend(
            read(
                "gh",
                &[
                    "pr",
                    "list",
                    "--state",
                    "merged",
                    "--base",
                    &name,
                    "--limit",
                    "500",
                    "--json",
                    "headRefOid",
                    "--jq",
                    ".[].headRefOid",
                ],
            )
            .unwrap_or_default()
            .lines()
            .map(str::to_owned),
        );
    }
    let changes = patches(&[
        "log",
        "-p",
        "--no-merges",
        "--format=commit %H",
        "-n",
        "1000",
        &target,
    ]);
    let threshold = env::var("OPEN_WORK_LANDED_PCT")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(90);
    Base {
        name,
        target,
        merged,
        changes,
        threshold,
    }
    .branches(&mut report);
    if signed_in {
        let prs = read(
            "gh",
            &[
                "pr",
                "list",
                "--author",
                "@me",
                "--state",
                "open",
                "--json",
                "number,title,headRefName,isDraft",
                "--jq",
                ".[] | [.number, .title, .headRefName, .isDraft] | @tsv",
            ],
        )
        .unwrap_or_default();
        for line in prs.lines() {
            if let [id, title, branch, draft] = line.split('\t').collect::<Vec<_>>().as_slice() {
                let suffix = if *draft == "true" { ", draft" } else { "" };
                report.item(format!("PR #{id} ({branch}{suffix}): {title}"));
            }
        }
    } else {
        println!("(gh not signed in: open PRs not listed; branches above still cover them)");
    }
    if report.found {
        println!(
            "-> continue these before starting a new task (finish, or wrap up into a draft PR)"
        );
    } else {
        println!("none");
    }
}
