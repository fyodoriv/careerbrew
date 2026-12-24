//! The review inventory of an approved work-day watch step (#394): the open
//! pull requests of one GitHub.com repository that are ready for a review
//! offer. It reads GitHub with `gh api graphql` and refuses a list it cannot
//! prove complete and stable.

use serde_json::Value;
use std::collections::BTreeSet;
use std::io::Read;
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};
use wait_timeout::ChildExt;

/// Set by the watch runner: it already owns this process group.
pub const GROUP_OWNER_ENV: &str = "CAREERBREW_REVIEW_GROUP_OWNER";
pub const QUERY: &str = r#"
query($owner: String!, $repo: String!, $cursor: String) {
  viewer { id }
  repository(owner: $owner, name: $repo) {
    nameWithOwner
    pullRequests(first: 50, after: $cursor, states: [OPEN], orderBy: {field: CREATED_AT, direction: ASC}) {
      pageInfo { hasNextPage endCursor }
      nodes {
        url number state author { ... on User { id } } isDraft mergeable headRefOid
        commits(last: 1) { nodes { commit { oid statusCheckRollup { state } } } }
        reviewThreads(first: 50) { pageInfo { hasNextPage } nodes { isResolved } }
        reviewRequests { totalCount }
        reviews(first: 50) { pageInfo { hasNextPage } nodes { state submittedAt } }
      }
    }
  }
}
"#;
pub const MAX_PAGE_BYTES: usize = 512 * 1024;
const MAX_CURSOR: usize = 4096;

#[derive(Clone, Copy)]
pub struct Limits {
    pub pages: usize,
    pub output_bytes: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            pages: 20,
            output_bytes: 256 * 1024,
        }
    }
}

/// One complete traversal: the ready links, and every provider fact it read.
#[derive(Debug, PartialEq)]
pub struct Traversal {
    pub ready: Vec<String>,
    seen: Vec<String>,
}

type Fetch<'a> = dyn FnMut(Option<&str>) -> Result<Value, String> + 'a;

fn key<'a>(value: &'a Value, name: &str) -> Result<&'a Value, String> {
    value.get(name).ok_or_else(|| format!("missing {name}"))
}

/// Python truth of a JSON value.
fn truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64() != Some(0.0),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    }
}

/// The rows of a connection that fits in one page.
fn complete_nodes(connection: &Value) -> Option<&Vec<Value>> {
    let more = connection.get("pageInfo")?.get("hasNextPage")?;
    if more != &Value::Bool(false) {
        return None;
    }
    connection.get("nodes")?.as_array()
}

/// True only when every fact a review offer needs is present and good.
fn ready(pr: &Value, viewer: &str) -> Option<()> {
    let text = |value: &Value, name: &str| value.get(name)?.as_str().map(str::to_owned);
    if text(pr.get("author")?, "id")? != viewer
        || text(pr, "state")? != "OPEN"
        || pr.get("isDraft")? != &Value::Bool(false)
        || text(pr, "mergeable")? != "MERGEABLE"
    {
        return None;
    }
    let [last] = pr.get("commits")?.get("nodes")?.as_array()?.as_slice() else {
        return None;
    };
    let commit = last.get("commit")?;
    let head = pr.get("headRefOid")?;
    if !truthy(head)
        || commit.get("oid")? != head
        || text(commit.get("statusCheckRollup")?, "state")? != "SUCCESS"
    {
        return None;
    }
    for thread in complete_nodes(pr.get("reviewThreads")?)? {
        if thread.get("isResolved")? != &Value::Bool(true) {
            return None;
        }
    }
    if pr.get("reviewRequests")?.get("totalCount")?.as_u64()? != 0 {
        return None;
    }
    for review in complete_nodes(pr.get("reviews")?)? {
        if text(review, "state")? != "PENDING" || !review.get("submittedAt")?.is_null() {
            return None;
        }
    }
    Some(())
}

/// The JSON line the watch step reads.
pub fn render(ready: &[String]) -> String {
    let rows = ready
        .iter()
        .map(|url| {
            format!(
                "{{\"url\": {}, \"owned\": true, \"open\": true, \"draft\": false, \
                 \"checks_green\": true, \"mergeable\": true, \"threads_resolved\": true, \
                 \"reviewer_requested\": false, \"review_submitted\": false}}",
                Value::from(url.as_str())
            )
        })
        .collect::<Vec<_>>()
        .join(", ");
    format!("{{\"complete\": true, \"pull_requests\": [{rows}]}}")
}

/// Read every page once. Any doubt is an error, never a shorter list.
pub fn collect_pages(
    owner: &str,
    repo: &str,
    deadline: Instant,
    limits: Limits,
    fetch: &mut Fetch<'_>,
    now: &mut dyn FnMut() -> Instant,
) -> Result<Traversal, String> {
    let name = format!("{owner}/{repo}");
    let mut seen = Vec::new();
    let mut cursor: Option<String> = None;
    let mut cursors = BTreeSet::new();
    let mut identities = BTreeSet::new();
    let mut viewer: Option<String> = None;
    let mut out = Vec::new();
    for _ in 0..limits.pages {
        if now() >= deadline {
            return Err("deadline exceeded".into());
        }
        let response = fetch(cursor.as_deref())?;
        if now() >= deadline {
            return Err("deadline exceeded".into());
        }
        if response.get("errors").is_some_and(truthy) {
            return Err("provider error".into());
        }
        let data = key(&response, "data")?;
        let current = key(key(data, "viewer")?, "id")?;
        let repository = key(data, "repository")?;
        let full = key(repository, "nameWithOwner")?;
        let (Some(current), Some(full)) = (current.as_str(), full.as_str()) else {
            return Err("provider identity differs".into());
        };
        if current.is_empty() || !full.eq_ignore_ascii_case(&name) {
            return Err("provider identity differs".into());
        }
        if viewer.as_deref().is_some_and(|old| old != current) {
            return Err("viewer changed".into());
        }
        viewer = Some(current.to_owned());
        seen.push(Value::from(vec![current, full]).to_string());
        let connection = key(repository, "pullRequests")?;
        let rows = key(connection, "nodes")?
            .as_array()
            .filter(|rows| rows.len() <= 50)
            .ok_or("invalid page")?;
        for pr in rows {
            let number = key(pr, "number")?.as_u64().filter(|number| *number >= 1);
            let url = key(pr, "url")?.as_str();
            let (Some(number), Some(url)) = (number, url) else {
                return Err("invalid or duplicate PR".into());
            };
            if !identities.insert(number)
                || !url.eq_ignore_ascii_case(&format!("https://github.com/{name}/pull/{number}"))
            {
                return Err("invalid or duplicate PR".into());
            }
            seen.push(pr.to_string());
            if ready(pr, current).is_some() {
                out.push(url.to_owned());
            }
        }
        let info = key(connection, "pageInfo")?;
        let more = key(info, "hasNextPage")?
            .as_bool()
            .ok_or("invalid page marker")?;
        if !more {
            let end = key(info, "endCursor")?;
            let bad = if rows.is_empty() {
                !end.is_null() || cursor.is_some()
            } else {
                !end.as_str().is_some_and(|end| {
                    !end.is_empty() && end.chars().count() <= MAX_CURSOR && !cursors.contains(end)
                })
            };
            if bad {
                return Err("invalid terminal cursor".into());
            }
            if render(&out).len() + 1 > limits.output_bytes {
                return Err("inventory too large".into());
            }
            if now() >= deadline {
                return Err("deadline exceeded".into());
            }
            return Ok(Traversal { ready: out, seen });
        }
        if rows.is_empty() {
            return Err("empty nonterminal page".into());
        }
        let next = info
            .get("endCursor")
            .and_then(Value::as_str)
            .filter(|next| !next.is_empty() && next.chars().count() <= MAX_CURSOR)
            .ok_or("invalid page cursor")?;
        if !cursors.insert(next.to_owned()) {
            return Err("invalid page cursor".into());
        }
        cursor = Some(next.to_owned());
    }
    Err("page limit exceeded".into())
}

/// Two identical traversals detect a change between reads. They are not an
/// atomic snapshot.
pub fn stable_inventory(
    owner: &str,
    repo: &str,
    deadline: Instant,
    limits: Limits,
    fetch: &mut Fetch<'_>,
) -> Result<Vec<String>, String> {
    let first = collect_pages(owner, repo, deadline, limits, fetch, &mut Instant::now)?;
    let second = collect_pages(owner, repo, deadline, limits, fetch, &mut Instant::now)?;
    if first != second {
        return Err("inventory changed during traversal".into());
    }
    Ok(second.ready)
}

/// What the cleanup needs from the request's child.
pub trait Owned {
    fn running(&mut self) -> bool;
    fn kill_leader(&mut self);
    fn reap(&mut self);
}

impl Owned for Child {
    fn running(&mut self) -> bool {
        matches!(self.try_wait(), Ok(None))
    }
    fn kill_leader(&mut self) {
        let _ = self.kill();
    }
    fn reap(&mut self) {
        let _ = self.wait();
    }
}

/// Stop this request and reap its direct child; the outer owner kills a
/// shared group.
pub fn stop_owned_group(
    child: &mut impl Owned,
    outer_owned: bool,
    kill_group: &mut dyn FnMut() -> std::io::Result<()>,
) -> Result<(), String> {
    let gone = |error: &std::io::Error| error.raw_os_error() == Some(libc::ESRCH);
    if outer_owned {
        child.kill_leader();
    } else if let Err(error) = kill_group() {
        if error.raw_os_error() == Some(libc::EPERM) {
            if child.running() {
                child.kill_leader();
            }
            // macOS can refuse a group with a live or unreaped leader.
            child.reap();
            return match kill_group() {
                Err(error) if !gone(&error) => Err("cannot stop the request".into()),
                _ => Ok(()),
            };
        }
        if !gone(&error) {
            return Err("cannot stop the request".into());
        }
    }
    child.reap();
    Ok(())
}

/// One GraphQL page from `gh`, bounded in time and size.
pub fn fetch_page(
    program: &std::ffi::OsStr,
    owner: &str,
    repo: &str,
    cursor: Option<&str>,
    deadline: Instant,
    outer_owned: bool,
) -> Result<Value, String> {
    let mut command = Command::new(program);
    command
        .args(["api", "--hostname", "github.com", "graphql", "-f"])
        .arg(format!("query={QUERY}"))
        .args(["-f", &format!("owner={owner}")])
        .args(["-f", &format!("repo={repo}")]);
    if let Some(cursor) = cursor {
        command.args(["-f", &format!("cursor={cursor}")]);
    }
    command
        .env("GH_PROMPT_DISABLED", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let (status, data) =
        capture_bounded(command, deadline, outer_owned, MAX_PAGE_BYTES).map_err(|error| {
            if error == "cannot start command" {
                "cannot start gh".into()
            } else {
                error
            }
        })?;
    if !status.success() {
        return Err("provider failed".into());
    }
    serde_json::from_slice(&data).map_err(|_| "invalid JSON".into())
}

pub(crate) fn capture_bounded(
    mut command: Command,
    deadline: Instant,
    outer_owned: bool,
    max_bytes: usize,
) -> Result<(std::process::ExitStatus, Vec<u8>), String> {
    if !outer_owned {
        command.process_group(0);
    }
    let mut child = command.spawn().map_err(|_| "cannot start command")?;
    let result = read_capture(&mut child, deadline, max_bytes);
    let group = child.id() as libc::pid_t;
    stop_owned_group(&mut child, outer_owned, &mut || {
        // SAFETY: killpg reads two integers and touches no memory.
        if unsafe { libc::killpg(group, libc::SIGKILL) } == 0 {
            Ok(())
        } else {
            Err(std::io::Error::last_os_error())
        }
    })?;
    result
}

fn read_capture(
    child: &mut Child,
    deadline: Instant,
    max_bytes: usize,
) -> Result<(std::process::ExitStatus, Vec<u8>), String> {
    let left = || deadline.saturating_duration_since(Instant::now());
    let mut pipe = child.stdout.take().ok_or("no output")?;
    let (send, receive) = mpsc::sync_channel::<Vec<u8>>(1);
    // The reader ends at end of file, on an error, or when the receiver goes.
    std::thread::spawn(move || {
        let mut chunk = [0u8; 8192];
        while let Ok(read) = pipe.read(&mut chunk) {
            if send.send(chunk[..read].to_vec()).is_err() || read == 0 {
                break;
            }
        }
    });
    let mut data = Vec::new();
    loop {
        if left() == Duration::ZERO {
            return Err("timed out".into());
        }
        let chunk = receive.recv_timeout(left()).map_err(|_| "timed out")?;
        if chunk.is_empty() {
            break;
        }
        data.extend_from_slice(&chunk);
        if data.len() > max_bytes {
            return Err("page too large".into());
        }
    }
    match child.wait_timeout(left()) {
        Ok(Some(status)) => Ok((status, data)),
        Ok(None) => Err("timed out".into()),
        _ => Err("provider failed".into()),
    }
}
