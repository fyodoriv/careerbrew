//! `cargo xtask python-growth`: the gate step that stops new Python features
//! (issue #1392, owner decision of 22 December 2026; the rule is in AGENTS.md).
//!
//! It always prints the product Python line count (every `*.py` outside
//! `tests/`). On a pull request it also judges the change: a feature adds no net product Python, a
//! `fix:` or `security:` change adds at most `FIX_LIMIT` net lines. A merge
//! train is judged one member at a time, and its net total is printed.
//!
//! The pull request comes from the event file GitHub writes on the runner, so
//! no variable or label of this repository skips the step.

use chrono::NaiveDate;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
    process::{Command, ExitCode},
};

/// The most net product Python lines one fix may add.
const FIX_LIMIT: i64 = 150;
/// Changes open at the decision that may still land:
/// `<number>,<first commit>,<most net lines>,<last day>,<note>`.
const ALLOWED: &str = "config/python-growth-allowed.csv";
const PRODUCT: [&str; 2] = [":(glob)**/*.py", ":(exclude)tests/"];
const NO_BASE: &str = "cannot find where this pull request left main. \
    Run `git fetch origin main`, or set `fetch-depth: 0` in the checkout.";
const MAIN: &str = "refs/remotes/origin/main";
const ADVICE: &str =
    "Write it in Rust or TypeScript, or make it a fix (title `fix:` or `security:`). \
    After a new title, push a commit: a re-run keeps the old title. \
    An open branch with a row in config/python-growth-allowed.csv must merge main to use it. \
    See AGENTS.md, \"No new Python features\".";

struct Pull {
    number: u64,
    title: String,
    branch: String,
    head: String,
}

impl Pull {
    /// The branch or title says it is a train. It is judged as one only when it also merged a member.
    fn says_train(&self) -> bool {
        self.branch.starts_with("train/") || self.title.to_lowercase().contains("merge train")
    }
}

struct Allowed {
    number: u64,
    commit: String,
    lines: i64,
    until: NaiveDate,
}

impl Allowed {
    /// Whether the row still covers a change of `net` lines; if not, say why.
    fn covers(&self, net: i64) -> bool {
        let number = self.number;
        if chrono::Utc::now().date_naive() > self.until {
            println!(
                "python-growth: the row of #{number} in {ALLOWED} ended on {}",
                self.until
            );
            false
        } else if net > self.lines {
            println!(
                "python-growth: the row of #{number} in {ALLOWED} allows {} net lines, not {net}",
                self.lines
            );
            false
        } else {
            true
        }
    }
}

/// One commit of the pull request that is not a merge and not on main.
struct Change {
    subject: String,
    body: String,
    net: i64,
    files: BTreeMap<String, i64>,
}

fn git(root: &Path, args: &[&str]) -> Result<String, String> {
    let out = Command::new("git")
        .current_dir(root)
        .args(args)
        .output()
        .map_err(|_| "cannot run git".to_owned())?;
    if !out.status.success() {
        return Err(format!(
            "git {} failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Lines added minus lines removed, from `--numstat` rows.
fn net(numstat: &str) -> i64 {
    numstat
        .lines()
        .filter_map(|line| {
            let mut fields = line.split('\t');
            let added: i64 = fields.next()?.parse().ok()?;
            let removed: i64 = fields.next()?.parse().ok()?;
            Some(added - removed)
        })
        .sum()
}

/// The net lines of each file in `--numstat` rows.
fn by_file(numstat: &str) -> BTreeMap<String, i64> {
    numstat
        .lines()
        .filter_map(|line| Some((line.rsplit_once('\t')?.1.to_owned(), net(line))))
        .collect()
}

/// The number `wc -l` gives for every tracked product Python file.
pub(crate) fn product_lines(root: &Path) -> Result<usize, String> {
    let files = git(root, &[&["ls-files", "-z", "--"][..], &PRODUCT].concat())?;
    files
        .split('\0')
        .filter(|path| !path.is_empty())
        .try_fold(0, |total, path| {
            let bytes =
                std::fs::read(root.join(path)).map_err(|_| format!("cannot read {path}"))?;
            Ok(total + bytes.iter().filter(|b| **b == b'\n').count())
        })
}

/// The type of a conventional header: `fix(jobs)!: x` is `("fix", true)`.
fn kind(title: &str) -> (&str, bool) {
    let Some((head, _)) = title.split_once(':') else {
        return ("", false);
    };
    let breaking = head.ends_with('!');
    let head = head.trim_end_matches('!');
    let name = head.split_once('(').map_or(head, |(name, _)| name);
    (name, breaking)
}

fn is_fix(title: &str) -> bool {
    matches!(kind(title), ("fix" | "security", false))
}

fn is_feature(title: &str, body: &str) -> bool {
    let (name, breaking) = kind(title);
    matches!(name, "feat" | "perf") || breaking || body.contains("BREAKING CHANGE:")
}

/// Why this change may not land, or `None`.
fn refusal(label: &str, fix: bool, net: i64) -> Option<String> {
    if net <= 0 {
        None
    } else if !fix {
        Some(format!(
            "{label} adds {net} net lines of product Python and is not a fix."
        ))
    } else if net > FIX_LIMIT {
        Some(format!(
            "{label} is a fix that adds {net} net lines of product Python; the limit is {FIX_LIMIT}. Split it."
        ))
    } else {
        None
    }
}

fn pull_request(event: &Path) -> Result<Pull, String> {
    let text = std::fs::read_to_string(event).map_err(|_| "cannot read the event file")?;
    let value: serde_json::Value =
        serde_json::from_str(&text).map_err(|_| "the event file is not JSON")?;
    let pr = &value["pull_request"];
    let field = |v: &serde_json::Value| v.as_str().map(str::to_owned);
    match (
        pr["number"].as_u64(),
        field(&pr["title"]),
        field(&pr["head"]["ref"]),
        field(&pr["head"]["sha"]),
    ) {
        (Some(number), Some(title), Some(branch), Some(head))
            if !head.is_empty() && head.bytes().all(|b| b.is_ascii_hexdigit()) =>
        {
            Ok(Pull {
                number,
                title,
                branch,
                head,
            })
        }
        _ => Err("the event file names no pull request".into()),
    }
}

/// The allowed list as main had it where the change left it, so a change
/// cannot allow itself; no file there allows nothing.
fn allowed(root: &Path, base: &str) -> Result<Vec<Allowed>, String> {
    if git(root, &["ls-tree", "--name-only", base, "--", ALLOWED])?.is_empty() {
        if root.join(ALLOWED).is_file() {
            println!("python-growth: {ALLOWED} is not on main where this branch left it; merge main to use a row");
        }
        return Ok(Vec::new());
    }
    git(root, &["show", &format!("{base}:{ALLOWED}")])?
        .lines()
        .filter(|line| !line.trim().is_empty() && !line.starts_with('#'))
        .map(|line| {
            let mut fields = line.splitn(5, ',');
            let number = fields.next().and_then(|n| n.parse().ok());
            let commit = fields.next().filter(|c| c.len() == 40);
            let lines = fields.next().and_then(|n| n.parse().ok());
            let until = fields.next().and_then(|d| d.parse().ok());
            match (number, commit, lines, until) {
                (Some(number), Some(commit), Some(lines), Some(until)) => Ok(Allowed {
                    number,
                    commit: commit.to_owned(),
                    lines,
                    until,
                }),
                _ => Err(format!("{ALLOWED}: bad row: {line}")),
            }
        })
        .collect()
}

/// The commits in `base..tip` that are not on main, merges left out.
fn commits(root: &Path, range: &[&str]) -> Result<BTreeSet<String>, String> {
    let mut args = vec!["rev-list", "--no-merges"];
    args.extend(range);
    Ok(git(root, &args)?.lines().map(str::to_owned).collect())
}

fn change(root: &Path, commit: &str) -> Result<Change, String> {
    let message = git(root, &["log", "-1", "--format=%s%x00%b", commit])?;
    let (subject, body) = message.split_once('\0').unwrap_or((&message, ""));
    let show = [
        "show",
        "--no-renames",
        "--numstat",
        "--format=",
        commit,
        "--",
    ];
    let numstat = git(root, &[&show[..], &PRODUCT].concat())?;
    Ok(Change {
        subject: subject.to_owned(),
        body: body.to_owned(),
        net: net(&numstat),
        files: by_file(&numstat),
    })
}

/// The member branches of a train: each merge on the first-parent line whose
/// merged side is not on main. A train merged into a train gives its members.
/// Each commit goes to the first member that brought it.
fn members(
    root: &Path,
    tip: &str,
    exclude: &[String],
    taken: &mut BTreeSet<String>,
    found: &mut BTreeMap<String, Vec<String>>,
) -> Result<(), String> {
    let mut args = vec![
        "rev-list",
        "--first-parent",
        "--merges",
        "--reverse",
        "--parents",
        tip,
    ];
    args.extend(exclude.iter().map(String::as_str));
    for row in git(root, &args)?.lines() {
        let ids: Vec<&str> = row.split(' ').collect();
        let [_, first, second] = ids[..] else {
            continue;
        };
        let mut before: Vec<String> = exclude.to_vec();
        before.push(format!("^{first}"));
        let subject = git(root, &["log", "-1", "--format=%s", second])?;
        if subject.to_lowercase().contains("train") {
            members(root, second, &before, taken, found)?;
        }
        let mut range = vec![second];
        range.extend(before.iter().map(String::as_str));
        let own: Vec<String> = commits(root, &range)?
            .into_iter()
            .filter(|commit| taken.insert(commit.clone()))
            .collect();
        if !own.is_empty() {
            found.insert(second.to_owned(), own);
        }
    }
    Ok(())
}

fn judge(root: &Path, pull: &Pull) -> Result<Vec<String>, String> {
    let head = pull.head.as_str();
    let base = git(root, &["merge-base", MAIN, head])
        .map_err(|_| NO_BASE.to_owned())?
        .trim()
        .to_owned();
    let diff = ["diff", "--no-renames", "--numstat", &base, head, "--"];
    let numstat = git(root, &[&diff[..], &PRODUCT].concat())?;
    let total = net(&numstat);
    let allowed = allowed(root, &base)?;
    let on_main = format!("^{MAIN}");
    let all = commits(root, &[head, &on_main])?;
    println!(
        "python-growth: pull request #{} changes product Python by {total:+} net lines",
        pull.number
    );
    let mut taken = BTreeSet::new();
    let mut found = BTreeMap::new();
    if pull.says_train() {
        members(root, head, &[on_main], &mut taken, &mut found)?;
    }
    // A name alone makes no train: without a merged member, commit subjects would replace the title.
    if found.is_empty() {
        let once = allowed
            .iter()
            .any(|a| a.number == pull.number && all.contains(&a.commit) && a.covers(total));
        if once {
            println!(
                "python-growth: #{} was open at the decision and is allowed ({ALLOWED})",
                pull.number
            );
            return Ok(Vec::new());
        }
        let label = format!("#{} ({})", pull.number, pull.title);
        return Ok(refusal(&label, is_fix(&pull.title), total)
            .into_iter()
            .collect());
    }

    let mut problems = Vec::new();
    let mut counted = 0;
    let mut merged = by_file(&numstat);
    for (tip, own) in &found {
        let changes = own
            .iter()
            .map(|c| change(root, c))
            .collect::<Result<Vec<_>, _>>()?;
        let sum: i64 = changes.iter().map(|c| c.net).sum();
        counted += sum;
        for (file, lines) in changes.iter().flat_map(|c| &c.files) {
            *merged.entry(file.clone()).or_default() -= lines;
        }
        // The pinned first commit proves which pull request this is; a title or a merge message cannot.
        if let Some(a) = allowed
            .iter()
            .find(|a| own.contains(&a.commit) && a.covers(sum))
        {
            println!(
                "python-growth: train member #{}: {sum:+} lines, allowed ({ALLOWED})",
                a.number
            );
            continue;
        }
        let fix = changes.iter().any(|c| is_fix(&c.subject))
            && !changes.iter().any(|c| is_feature(&c.subject, &c.body));
        let name = changes
            .iter()
            .find(|c| c.net > 0)
            .map_or("", |c| c.subject.as_str());
        println!("python-growth: train member {}: {sum:+} lines", &tip[..12]);
        problems.extend(refusal(
            &format!("train member {} ({name})", &tip[..12]),
            fix,
            sum,
        ));
    }
    // The train's own commits: each one that adds Python is a fix, and together they keep the limit.
    let mut own = 0;
    let mut fixes = 0;
    let mut own_files = BTreeMap::<String, i64>::new();
    for commit in all.difference(&taken) {
        let c = change(root, commit)?;
        own += c.net;
        for (file, lines) in &c.files {
            *own_files.entry(file.clone()).or_default() += lines;
        }
        if is_fix(&c.subject) {
            fixes += c.net.max(0);
        } else if c.net > 0 {
            problems.extend(refusal(
                &format!("train commit {} ({})", &commit[..12], c.subject),
                false,
                c.net,
            ));
        }
    }
    // Lines that no commit holds came from the resolution of a merge. The train may take such
    // lines away again, but only a net deletion in the same file counts, and it counts once.
    let removed: i64 = own_files
        .iter()
        .map(|(file, own)| {
            let from_merges = merged.get(file).copied().unwrap_or_default() - own;
            from_merges.min(-own).max(0)
        })
        .sum();
    problems.extend(refusal(
        "the train's own commits together",
        own + removed <= fixes,
        own + removed,
    ));
    let resolved = total - counted - own - removed;
    if resolved > 0 {
        problems.extend(refusal("the train's merge resolutions", false, resolved));
    }
    println!("python-growth: the whole train: {total:+} net lines");
    Ok(problems)
}

fn run(root: &Path, event: Option<&Path>) -> Result<Vec<String>, String> {
    println!(
        "python-growth: product Python lines (*.py outside tests/): {}",
        product_lines(root)?
    );
    match event {
        Some(event) => judge(root, &pull_request(event)?),
        None => {
            println!("python-growth: not a pull request run, so no change to judge");
            Ok(Vec::new())
        }
    }
}

/// Exit 0: the change may land; 1: it may not, or it cannot be read.
pub(crate) fn command() -> ExitCode {
    let pull = std::env::var("GITHUB_EVENT_NAME").is_ok_and(|name| name == "pull_request");
    let event = std::env::var_os("GITHUB_EVENT_PATH");
    let event = match (pull, &event) {
        (false, _) => None,
        (true, Some(path)) => Some(Path::new(path)),
        (true, None) => Some(Path::new("")),
    };
    match run(Path::new("."), event) {
        Ok(problems) if problems.is_empty() => ExitCode::SUCCESS,
        Ok(problems) => {
            for problem in problems {
                eprintln!("python-growth: {problem}");
            }
            eprintln!("python-growth: {ADVICE}");
            ExitCode::FAILURE
        }
        Err(reason) => {
            eprintln!("python-growth: {reason}");
            ExitCode::FAILURE
        }
    }
}
