//! Poll a repository with a single deadline across all reads.
const QUERY: &str = r#"
query($owner: String!, $name: String!, $endCursor: String) {
  repository(owner: $owner, name: $name) {
    defaultBranchRef { name target { oid } }
    issues(first: 100, after: $endCursor, orderBy: {field: CREATED_AT, direction: ASC}) {
      nodes { number updatedAt }
      pageInfo { hasNextPage endCursor }
    }
  }
}
"#;
use serde::Deserialize;
use std::{
    collections::HashMap,
    io::{self, Read, Seek, Write},
    process::{Command, ExitCode, Stdio},
    time::{Duration, Instant},
};
use wait_timeout::ChildExt;

#[derive(Deserialize)]
struct Page {
    data: Data,
}
#[derive(Deserialize)]
struct Data {
    repository: Repo,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Repo {
    default_branch_ref: Option<Head>,
    issues: Issues,
}
#[derive(Deserialize, PartialEq)]
struct Head {
    name: String,
    target: Target,
}
#[derive(Deserialize, PartialEq)]
struct Target {
    oid: String,
}
#[derive(Deserialize)]
struct Issues {
    nodes: Vec<Issue>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Issue {
    number: u64,
    updated_at: String,
}
struct Snapshot {
    head: Option<Head>,
    order: Vec<u64>,
    issues: HashMap<u64, String>,
}
enum Reply {
    Data(Snapshot),
    Limited,
    Timeout,
}

fn parse(bytes: &[u8]) -> io::Result<Reply> {
    let pages: Vec<Page> = serde_json::from_slice(bytes)?;
    if pages.is_empty() {
        return Err(io::Error::other("empty response"));
    }
    let mut snapshot = Snapshot {
        head: None,
        order: vec![],
        issues: HashMap::new(),
    };
    for page in pages {
        let repo = page.data.repository;
        snapshot.head = repo.default_branch_ref;
        for issue in repo.issues.nodes {
            if snapshot
                .issues
                .insert(issue.number, issue.updated_at)
                .is_none()
            {
                snapshot.order.push(issue.number)
            }
        }
    }
    Ok(Reply::Data(snapshot))
}

fn read(repo: &str, remaining: Duration) -> io::Result<Reply> {
    let (owner, name) = repo.split_once('/').unwrap();
    let mut stdout = tempfile::tempfile()?;
    let mut stderr = tempfile::tempfile()?;
    let mut child = Command::new("gh")
        .args([
            "api",
            "graphql",
            "--paginate",
            "--slurp",
            "-f",
            &format!("query={QUERY}"),
            "-f",
            &format!("owner={owner}"),
            "-f",
            &format!("name={name}"),
        ])
        .stdin(Stdio::null())
        .stdout(stdout.try_clone()?)
        .stderr(stderr.try_clone()?)
        .spawn()?;
    let Some(status) = child.wait_timeout(remaining)? else {
        let _ = child.kill();
        child.wait()?;
        return Ok(Reply::Timeout);
    };
    let mut bytes = vec![];
    stdout.rewind()?;
    stdout.read_to_end(&mut bytes)?;
    if status.success() {
        return parse(&bytes);
    }
    stderr.rewind()?;
    stderr.read_to_end(&mut bytes)?;
    let msg = String::from_utf8_lossy(&bytes).to_ascii_lowercase();
    if ["rate limit", "rate_limited", "http 429"]
        .iter()
        .any(|s| msg.contains(s))
    {
        Ok(Reply::Limited)
    } else {
        Err(io::Error::other("GitHub read failed"))
    }
}

fn watch(
    repo: &str,
    interval: Duration,
    mut remaining: impl FnMut() -> Duration,
    mut sleep: impl FnMut(Duration),
    mut fetch: impl FnMut(Duration) -> io::Result<Reply>,
    mut out: impl Write,
    mut err: impl Write,
) -> io::Result<()> {
    let mut previous: Option<Snapshot> = None;
    loop {
        let left = remaining();
        if left.is_zero() {
            break;
        }
        let mut delay = interval;
        match fetch(left)? {
            Reply::Timeout => break,
            Reply::Limited => {
                delay = interval.max(Duration::from_secs(300));
                writeln!(
                    err,
                    "GitHub rate limit. Retry in {}s if time remains.",
                    delay.as_secs()
                )?;
            }
            Reply::Data(next) => {
                if let Some(old) = previous {
                    if old.head != next.head {
                        let head = next.head.as_ref().map_or_else(
                            || "(empty)".to_string(),
                            |h| format!("{} {}", h.name, h.target.oid),
                        );
                        writeln!(out, "{repo} head {head}")?;
                    }
                    for n in &next.order {
                        if old.issues.get(n) != next.issues.get(n) {
                            writeln!(out, "{repo} issue #{n} {}", next.issues[n])?;
                        }
                    }
                    out.flush()?;
                }
                previous = Some(next);
            }
        }
        sleep(delay.min(remaining()));
    }
    Ok(())
}

fn usage(message: &str) -> ! {
    eprintln!(
        "usage: watch-upstream OWNER/REPO [--interval SECONDS] [--timeout SECONDS]\n{message}"
    );
    std::process::exit(2)
}
fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    let mut repo = None;
    let (mut interval, mut timeout) = (60, 1800);
    while let Some(arg) = args.next() {
        let value = match arg.as_str() {
            "--interval" => &mut interval,
            "--timeout" => &mut timeout,
            _ if !arg.starts_with('-') && repo.is_none() => {
                repo = Some(arg);
                continue;
            }
            _ => usage("invalid argument"),
        };
        *value = args
            .next()
            .and_then(|v| v.parse::<u64>().ok())
            .filter(|v| *v > 0)
            .unwrap_or_else(|| usage("interval and timeout must be positive"));
    }
    let repo = repo.unwrap_or_default();
    let valid = |b: u8| b.is_ascii_alphanumeric() || b == b'-';
    if !repo.split_once('/').is_some_and(|(o, n)| {
        !o.is_empty()
            && !n.is_empty()
            && o.bytes().all(valid)
            && n.bytes().all(|b| valid(b) || b == b'_' || b == b'.')
    }) {
        usage("expected OWNER/REPO")
    }
    let start = Instant::now();
    let timeout = Duration::from_secs(timeout);
    if watch(
        &repo,
        Duration::from_secs(interval),
        || timeout.saturating_sub(start.elapsed()),
        std::thread::sleep,
        |t| read(&repo, t),
        io::stdout(),
        io::stderr(),
    )
    .is_err()
    {
        eprintln!(
            "Cannot read repository metadata. Check gh authentication and repository access."
        );
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn data(head: &str, time: &str) -> Reply {
        let page = |number: u64, t: &str| json!({"data":{"repository":{"defaultBranchRef":{"name":"trunk","target":{"oid":head}},"issues":{"nodes":[{"number":number,"updatedAt":t}]}}}});
        parse(json!([page(1, "t0"), page(2, time)]).to_string().as_bytes()).unwrap()
    }
    #[test]
    fn deadlines_pagination_and_rate_limits() {
        let left = std::cell::Cell::new(Duration::from_secs(304));
        let mut times = vec![];
        let mut replies = [
            data("abc", "t0"),
            data("abc", "t0"),
            Reply::Limited,
            data("def", "t0"),
            data("def", "t1"),
        ]
        .into_iter();
        let (mut out, mut err) = (vec![], vec![]);
        watch(
            "example/core",
            Duration::from_secs(1),
            || left.get(),
            |d| left.set(left.get() - d),
            |d| {
                times.push(d.as_secs());
                Ok(replies.next().unwrap())
            },
            &mut out,
            &mut err,
        )
        .unwrap();
        assert_eq!(times, [304, 303, 302, 2, 1]);
        assert_eq!(
            out,
            b"example/core head trunk def\nexample/core issue #2 t1\n"
        );
        assert_eq!(err, b"GitHub rate limit. Retry in 300s if time remains.\n");
    }
    #[test]
    fn partial_page_and_read_timeout_are_quiet() {
        assert!(parse(b"[{}]").is_err());
        let mut out = vec![];
        watch(
            "example/core",
            Duration::from_secs(1),
            || Duration::from_secs(8),
            |_| panic!("unexpected retry"),
            |_| Ok(Reply::Timeout),
            &mut out,
            io::sink(),
        )
        .unwrap();
        assert!(out.is_empty());
    }
}
