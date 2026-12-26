//! The GitHub review inventory offers only pull requests with complete
//! provider evidence. A synthetic `gh` stands in for GitHub.

use careerbrew_cli::review_inventory::{
    collect_pages, fetch_page, render, stable_inventory, stop_owned_group, Limits, Owned,
    GROUP_OWNER_ENV, MAX_PAGE_BYTES,
};
use serde_json::{json, Value};
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

const BIN: &str = env!("CARGO_BIN_EXE_review-github-inventory");
const FAILED: &str = "GitHub review inventory unavailable or incomplete\n";
const URL: &str = "https://github.com/example/review-demo/pull/41";

/// One test at a time writes and runs a script, or Linux can report the
/// script as busy.
fn lock() -> MutexGuard<'static, ()> {
    static LOCK: Mutex<()> = Mutex::new(());
    LOCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn script(dir: &Path, body: &str) -> PathBuf {
    let path = dir.join("gh");
    std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).unwrap();
    path
}

fn connection(nodes: Vec<Value>) -> Value {
    let end = if nodes.is_empty() {
        Value::Null
    } else {
        json!("fixture-end")
    };
    json!({"pageInfo": {"hasNextPage": false, "endCursor": end}, "nodes": nodes})
}

fn pr(number: u64) -> Value {
    json!({
        "url": format!("https://github.com/example/review-demo/pull/{number}"),
        "number": number,
        "state": "OPEN",
        "author": {"id": "owner-node"},
        "isDraft": false,
        "mergeable": "MERGEABLE",
        "headRefOid": "a".repeat(40),
        "commits": {"nodes": [{"commit": {"oid": "a".repeat(40), "statusCheckRollup": {"state": "SUCCESS"}}}]},
        "reviewThreads": connection(vec![json!({"isResolved": true})]),
        "reviewRequests": {"totalCount": 0},
        "reviews": connection(vec![]),
    })
}

fn page(nodes: Vec<Value>) -> Value {
    json!({"data": {"viewer": {"id": "owner-node"}, "repository": {
        "nameWithOwner": "Example/review-demo", "pullRequests": connection(nodes)}}})
}

/// A page that says another one follows.
fn open_page(nodes: Vec<Value>, cursor: &str) -> Value {
    let mut out = page(nodes);
    out["data"]["repository"]["pullRequests"]["pageInfo"] =
        json!({"hasNextPage": true, "endCursor": cursor});
    out
}

/// One traversal over the given pages, in order.
fn traverse(pages: &[Value], limits: Limits) -> Result<Vec<String>, String> {
    let mut left = pages.iter();
    collect_pages(
        "example",
        "review-demo",
        Instant::now() + Duration::from_secs(60),
        limits,
        &mut |_| left.next().cloned().ok_or_else(|| "no more pages".into()),
        &mut Instant::now,
    )
    .map(|traversal| traversal.ready)
}

fn one(pages: &[Value]) -> Result<Vec<String>, String> {
    traverse(pages, Limits::default())
}

#[test]
fn a_complete_ready_pr_is_offered_with_every_fact() {
    let ready = one(&[page(vec![pr(41)])]).unwrap();
    assert_eq!(ready, [URL]);
    assert_eq!(
        render(&ready),
        format!(
            "{{\"complete\": true, \"pull_requests\": [{{\"url\": \"{URL}\", \"owned\": true, \
             \"open\": true, \"draft\": false, \"checks_green\": true, \"mergeable\": true, \
             \"threads_resolved\": true, \"reviewer_requested\": false, \
             \"review_submitted\": false}}]}}"
        )
    );
}

#[test]
fn missing_stale_or_ineligible_evidence_drops_the_row() {
    let head = "a".repeat(40);
    for (field, value) in [
        ("headRefOid", json!("b".repeat(40))),
        (
            "commits",
            json!({"nodes": [{"commit": {"oid": head, "statusCheckRollup": null}}]}),
        ),
        ("author", json!({"id": "other-node"})),
        ("author", Value::Null),
        ("state", json!("CLOSED")),
        ("isDraft", json!(true)),
        ("mergeable", json!("CONFLICTING")),
        (
            "reviewThreads",
            json!({"pageInfo": {"hasNextPage": true}, "nodes": []}),
        ),
        (
            "reviewThreads",
            json!({"pageInfo": {"hasNextPage": false}, "nodes": [{"isResolved": false}]}),
        ),
        ("reviewRequests", json!({"totalCount": 1})),
        (
            "reviews",
            json!({"pageInfo": {"hasNextPage": true}, "nodes": []}),
        ),
        (
            "reviews",
            json!({"pageInfo": {"hasNextPage": false}, "nodes": [{"state": "COMMENTED", "submittedAt": "2026-11-04T12:00:00Z"}]}),
        ),
    ] {
        let mut row = pr(41);
        row[field] = value.clone();
        let ready = one(&[page(vec![row])]).unwrap();
        assert!(ready.is_empty(), "{field} {value}");
    }
}

#[test]
fn a_truncated_repository_inventory_is_refused() {
    let truncated = open_page(vec![pr(41)], "fixture-end");
    assert!(one(std::slice::from_ref(&truncated)).is_err());
    assert!(one(&[truncated.clone(), truncated]).is_err());
}

#[test]
fn incomplete_or_inconsistent_pages_are_refused() {
    let first = open_page(vec![pr(41)], "cursor-one");
    let second = page(vec![pr(42)]);
    assert_eq!(one(&[first.clone(), second.clone()]).unwrap().len(), 2);
    let info = "/data/repository/pullRequests/pageInfo";
    let mut missing_cursor = first.clone();
    *missing_cursor.pointer_mut(info).unwrap() = json!({"hasNextPage": true});
    let mut invalid_marker = first.clone();
    *invalid_marker.pointer_mut(info).unwrap() =
        json!({"hasNextPage": "yes", "endCursor": "cursor-one"});
    let repeated_cursor = open_page(vec![pr(42)], "cursor-one");
    let duplicate = page(vec![pr(41)]);
    let mut viewer_changed = second.clone();
    viewer_changed["data"]["viewer"]["id"] = json!("another-viewer");
    let mut repo_changed = second.clone();
    repo_changed["data"]["repository"]["nameWithOwner"] = json!("example/another");
    let later_error = json!({"errors": [{"message": "synthetic"}]});
    for (case, pages) in [
        ("missing_cursor", [missing_cursor, second.clone()]),
        ("invalid_marker", [invalid_marker, second]),
        ("repeated_cursor", [first.clone(), repeated_cursor]),
        ("duplicate", [first.clone(), duplicate]),
        ("viewer_changed", [first.clone(), viewer_changed]),
        ("repo_changed", [first.clone(), repo_changed]),
        ("later_error", [first, later_error]),
    ] {
        let error = one(&pages).unwrap_err();
        assert_ne!(error, "no more pages", "{case}");
    }
}

#[test]
fn a_terminal_page_refuses_a_repeated_or_missing_cursor() {
    let first = open_page(vec![pr(41)], "next");
    for terminal in [
        json!({"hasNextPage": false, "endCursor": "next"}),
        json!({"hasNextPage": false}),
    ] {
        let mut second = page(vec![pr(42)]);
        second["data"]["repository"]["pullRequests"]["pageInfo"] = terminal.clone();
        assert!(one(&[first.clone(), second]).is_err(), "{terminal}");
    }
}

#[test]
fn an_empty_open_page_and_a_bad_terminal_cursor_are_refused() {
    assert_eq!(
        one(&[open_page(vec![], "next")]).unwrap_err(),
        "empty nonterminal page"
    );
    let mut no_cursor = page(vec![pr(41)]);
    no_cursor["data"]["repository"]["pullRequests"]["pageInfo"]["endCursor"] = Value::Null;
    assert_eq!(one(&[no_cursor]).unwrap_err(), "invalid terminal cursor");
    assert!(one(&[page(vec![])]).unwrap().is_empty());
}

#[test]
fn the_page_limit_is_enforced() {
    let pages = [1, 2, 3].map(|n| open_page(vec![pr(n)], &format!("cursor-{n}")));
    let limits = Limits {
        pages: 2,
        ..Limits::default()
    };
    assert_eq!(traverse(&pages, limits).unwrap_err(), "page limit exceeded");
    assert_eq!(Limits::default().pages, 20);
}

#[test]
fn the_output_limit_counts_the_newline() {
    let pages = [page(vec![pr(41)])];
    let length = render(&[URL.to_owned()]).len();
    let limits = |output_bytes| Limits {
        output_bytes,
        ..Limits::default()
    };
    assert_eq!(
        traverse(&pages, limits(length)).unwrap_err(),
        "inventory too large"
    );
    assert_eq!(traverse(&pages, limits(length + 1)).unwrap(), [URL]);
    assert_eq!(Limits::default().output_bytes, 256 * 1024);
}

/// The clock shows each of `seconds` after the start, one per reading.
fn with_clock(pages: &[Value], seconds: &[u64]) -> Result<Vec<String>, String> {
    let start = Instant::now();
    let mut readings = seconds.iter();
    let mut left = pages.iter();
    collect_pages(
        "example",
        "review-demo",
        start + Duration::from_secs(10),
        Limits::default(),
        &mut |_| left.next().cloned().ok_or_else(|| "no more pages".into()),
        &mut || start + Duration::from_secs(*readings.next().unwrap()),
    )
    .map(|traversal| traversal.ready)
}

#[test]
fn the_shared_deadline_refuses_a_late_page_and_a_late_validation() {
    let pages = [open_page(vec![pr(41)], "next"), page(vec![pr(42)])];
    assert_eq!(with_clock(&pages, &[0, 1, 2, 3, 4]).unwrap().len(), 2);
    for late in [&[0, 1, 2, 11][..], &[0, 1, 2, 3, 11], &[0, 1, 11], &[11]] {
        assert_eq!(
            with_clock(&pages, late).unwrap_err(),
            "deadline exceeded",
            "{late:?}"
        );
    }
}

#[test]
fn a_stable_inventory_needs_two_identical_traversals() {
    let same = page(vec![pr(41)]);
    let mut changed = same.clone();
    changed["data"]["repository"]["pullRequests"]["nodes"][0]["reviewRequests"]["totalCount"] =
        json!(1);
    let run = |pages: [Value; 2]| {
        let mut left = pages.into_iter();
        stable_inventory(
            "example",
            "review-demo",
            Instant::now() + Duration::from_secs(60),
            Limits::default(),
            &mut |_| left.next().ok_or_else(|| "no more pages".into()),
        )
    };
    assert_eq!(
        run([same.clone(), changed]).unwrap_err(),
        "inventory changed during traversal"
    );
    assert_eq!(run([same.clone(), same.clone()]).unwrap(), [URL]);

    // Not ready in both reads, so only the comparison of the facts can see this.
    let [first, second] = ["CONFLICTING", "UNKNOWN"].map(|value| {
        let mut read = same.clone();
        read["data"]["repository"]["pullRequests"]["nodes"][0]["mergeable"] = json!(value);
        read
    });
    assert_eq!(
        run([first, second]).unwrap_err(),
        "inventory changed during traversal"
    );
}

fn inventory(dir: &Path, repo: &str) -> Output {
    Command::new(BIN)
        .arg(repo)
        .env("PATH", format!("{}:/usr/bin:/bin", dir.display()))
        .env_remove(GROUP_OWNER_ENV)
        .output()
        .unwrap()
}

/// A `gh` that checks the request shape and prints one page file, or the
/// second page file when it gets the synthetic cursor.
fn provider(dir: &Path, first: &Value, second: Option<&Value>) {
    std::fs::write(dir.join("first.json"), first.to_string()).unwrap();
    if let Some(second) = second {
        std::fs::write(dir.join("second.json"), second.to_string()).unwrap();
    }
    let dir_text = dir.display();
    script(
        dir,
        &format!(
            "[ \"$1 $2 $3 $4\" = \"api --hostname github.com graphql\" ] || exit 2\n\
             [ \"$8\" = owner=example ] && [ \"${{10}}\" = repo=review-demo ] || exit 2\n\
             [ \"$GH_PROMPT_DISABLED\" = 1 ] || exit 2\n\
             case \"$*\" in *cursor=synthetic-cursor*) cat '{dir_text}/second.json';; \
             *) cat '{dir_text}/first.json';; esac"
        ),
    );
}

#[test]
fn the_program_reads_two_pages_without_losing_the_ready_pr() {
    let _lock = lock();
    let dir = tempfile::tempdir().unwrap();
    let others = (1..=50)
        .map(|number| {
            let mut row = pr(number);
            row["author"] = json!({"id": "other-node"});
            row
        })
        .collect();
    let second = page(vec![pr(51)]);
    provider(
        dir.path(),
        &open_page(others, "synthetic-cursor"),
        Some(&second),
    );
    let out = inventory(dir.path(), "example/review-demo");
    assert_eq!(out.status.code(), Some(0));
    let expected = render(&["https://github.com/example/review-demo/pull/51".to_owned()]);
    assert_eq!(
        String::from_utf8(out.stdout).unwrap(),
        format!("{expected}\n")
    );
}

#[test]
fn a_later_failure_prints_no_partial_inventory_and_no_detail() {
    let _lock = lock();
    let dir = tempfile::tempdir().unwrap();
    let first = open_page(vec![pr(41)], "synthetic-cursor");
    let error = json!({"errors": [{"message": "synthetic private detail"}]});
    provider(dir.path(), &first, Some(&error));
    let out = inventory(dir.path(), "example/review-demo");
    assert_eq!(out.status.code(), Some(1));
    assert!(out.stdout.is_empty());
    assert_eq!(String::from_utf8(out.stderr).unwrap(), FAILED);
}

#[test]
fn deep_or_failed_output_gives_one_fixed_line() {
    let _lock = lock();
    let dir = tempfile::tempdir().unwrap();
    for body in ["printf '%01000d' 0 | tr 0 '['", "echo '{}'; exit 1"] {
        script(dir.path(), body);
        let out = inventory(dir.path(), "example/review-demo");
        assert_eq!(out.status.code(), Some(1), "{body}");
        assert!(out.stdout.is_empty());
        assert_eq!(String::from_utf8(out.stderr).unwrap(), FAILED);
    }
}

#[test]
fn only_an_explicit_owner_and_repo_is_accepted() {
    let _lock = lock();
    let dir = tempfile::tempdir().unwrap();
    script(dir.path(), "exit 9");
    for bad in [
        "review-demo",
        "-x/review-demo",
        "example/.",
        "example/..",
        "a/b/c",
    ] {
        let out = inventory(dir.path(), bad);
        assert_eq!(out.status.code(), Some(2), "{bad}");
        assert!(out.stdout.is_empty());
        let err = String::from_utf8(out.stderr).unwrap();
        assert!(err.contains("use an explicit OWNER/REPO"), "{err}");
    }
}

fn request(gh: &Path, within: Duration) -> Result<Value, String> {
    fetch_page(
        gh.as_os_str(),
        "example",
        "review-demo",
        None,
        Instant::now() + within,
        false,
    )
}

#[test]
fn a_request_stops_at_its_deadline() {
    let _lock = lock();
    let dir = tempfile::tempdir().unwrap();
    let gh = script(dir.path(), "exec /bin/sleep 3");
    let start = Instant::now();
    assert_eq!(
        request(&gh, Duration::from_millis(200)).unwrap_err(),
        "timed out"
    );
    assert!(start.elapsed() < Duration::from_millis(1500));
}

#[test]
fn an_oversized_page_is_refused() {
    let _lock = lock();
    let dir = tempfile::tempdir().unwrap();
    let gh = script(dir.path(), "head -c 600000 /dev/zero");
    const { assert!(MAX_PAGE_BYTES < 600_000) };
    assert_eq!(
        request(&gh, Duration::from_secs(20)).unwrap_err(),
        "page too large"
    );
}

/// A `gh` whose own child waits for `release`, then writes `marker`.
fn with_descendant(dir: &Path) -> PathBuf {
    let text = dir.display();
    script(
        dir,
        &format!(
            "( i=0; while [ ! -e '{text}/release' ] && [ $i -lt 800 ]; do sleep 0.01; i=$((i+1)); done\n\
             [ -e '{text}/release' ] && : > '{text}/marker' ) </dev/null >/dev/null 2>&1 &\n\
             echo $! > '{text}/ready.tmp'; mv '{text}/ready.tmp' '{text}/ready'\n\
             exec /bin/sleep 6"
        ),
    )
}

/// The descendant dies, so releasing it writes nothing.
fn assert_descendant_gone(dir: &Path) {
    std::fs::write(dir.join("release"), "").unwrap();
    let pid: libc::pid_t = std::fs::read_to_string(dir.join("ready"))
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    let limit = Instant::now() + Duration::from_secs(2);
    // SAFETY: signal 0 only asks whether the process exists.
    while unsafe { libc::kill(pid, 0) } == 0 {
        assert!(Instant::now() < limit, "the gh descendant survived");
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(!dir.join("marker").exists());
}

#[test]
fn a_request_owns_its_descendants() {
    let _lock = lock();
    let dir = tempfile::tempdir().unwrap();
    let gh = with_descendant(dir.path());
    assert_eq!(
        request(&gh, Duration::from_secs(2)).unwrap_err(),
        "timed out"
    );
    assert_descendant_gone(dir.path());
}

#[test]
fn an_outer_owner_reaches_the_descendants() {
    let _lock = lock();
    let dir = tempfile::tempdir().unwrap();
    with_descendant(dir.path());
    let mut child = Command::new(BIN)
        .arg("example/review-demo")
        .env("PATH", format!("{}:/usr/bin:/bin", dir.path().display()))
        .env(GROUP_OWNER_ENV, "1")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()
        .unwrap();
    let limit = Instant::now() + Duration::from_secs(5);
    while !dir.path().join("ready").exists() {
        assert!(Instant::now() < limit, "the gh descendant did not start");
        std::thread::sleep(Duration::from_millis(10));
    }
    // SAFETY: killpg reads two integers and touches no memory.
    assert_eq!(
        unsafe { libc::killpg(child.id() as libc::pid_t, libc::SIGKILL) },
        0
    );
    child.wait().unwrap();
    assert_descendant_gone(dir.path());
}

struct Fake {
    running: bool,
    kills: usize,
    waits: usize,
}

impl Owned for Fake {
    fn running(&mut self) -> bool {
        self.running
    }
    fn kill_leader(&mut self) {
        self.kills += 1;
    }
    fn reap(&mut self) {
        self.waits += 1;
    }
}

#[test]
fn a_refused_group_kill_still_kills_and_reaps_the_owned_leader() {
    for (running, kills) in [(false, 0), (true, 1)] {
        let mut child = Fake {
            running,
            kills: 0,
            waits: 0,
        };
        let mut calls = 0;
        stop_owned_group(&mut child, false, &mut || {
            calls += 1;
            Err(io::Error::from_raw_os_error(if calls == 1 {
                libc::EPERM
            } else {
                libc::ESRCH
            }))
        })
        .unwrap();
        assert_eq!((child.kills, child.waits, calls), (kills, 1, 2));
    }
}

/// The cleanup-error rule of the saved cycle: the error is returned, and
/// nothing waits for a child that may still run.
#[test]
fn a_failed_group_kill_is_returned_without_a_wait() {
    let mut child = Fake {
        running: true,
        kills: 0,
        waits: 0,
    };
    let refused = stop_owned_group(&mut child, false, &mut || {
        Err(io::Error::from_raw_os_error(libc::EINVAL))
    });
    assert!(refused.is_err());
    assert_eq!((child.kills, child.waits), (0, 0));
}
