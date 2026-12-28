//! Native CLI handlers owned by `rust-28b2` (see `steps/mod.rs`): the five
//! commands rust-28b wave 1 left on Python because they read git or machine
//! state. Each handler serves only the cases its parity tests pin with a
//! fake `git` on `PATH` (`crates/cbcli/tests/common/mod.rs`, `fake_tools`)
//! or with a settings error Python raises before any git, plugin or write.
//! Every other case refuses (exit 64) and Python runs it.
use super::rust14::{cli_error, context_ok, event_version_ok, get, inputs_ok, read_yaml};
use super::Ctx;
use crate::args::Parsed;
use crate::Outcome;
use careerbrew_vault::canon::Canon;
use std::path::Path;
use std::process::Command;

/// The route keys this module serves. Each one must be routed `native` in
/// `config/native-routes.txt` and have a parity case in
/// `crates/cbcli/tests/step_rust28b2.rs`.
pub const COMMANDS: &[&str] = &[
    "learn.replay.measure",
    "peer.status",
    "day.run",
    "indie.run",
    "work.collect",
];

/// This module's entry in `super::STEPS`, collected by `build.rs`.
pub const STEP: super::Step = super::Step {
    id: "rust-28b2",
    commands: COMMANDS,
    run,
};

/// Runs one of `COMMANDS`; None refuses (exit 64) and Python runs it.
/// Replay and peer status never hand over: what they cannot read is damaged.
pub fn run(name: &str, args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    let done = handled(name, args, ctx);
    // A pinned clock, a zone or a plugin folder that this reader does not
    // share still hands over: that is no damage to the repository or a record.
    if !(ready_for(name, ctx) && event_version_ok()) {
        return done;
    }
    match name {
        "learn.replay.measure" => done.or_else(|| {
            unreadable("the repository cannot be read; give a git repository as an absolute path, check it with git fsck, then try again")
        }),
        "peer.status" => done.or_else(|| {
            unreadable("a saved peer record, lesson file or setting cannot be read; find the damaged file with `careerbrew data show <file> --keys`, then fix it with `careerbrew data edit <file>`")
        }),
        _ => done,
    }
}

fn ready_for(name: &str, ctx: &Ctx) -> bool {
    // `day run` reads an installed plugin itself. `peers.status` and `indie run`
    // read repos, git, and local records, never a plugin file, so an installed
    // plugin only adds redaction terms. The others do not read a plugin.
    match name {
        "day.run" | "peer.status" | "indie.run" => context_ok(ctx),
        // Replay reads no plugin resources. Only say() uses the terms. Do
        // not let the manifest reader create a missing installation folder.
        "learn.replay.measure" => {
            (!ctx.plugins_present() || ctx.root.join("plugins").is_dir())
                && context_ok(ctx)
                && super::rust16::zone_settings(&ctx.root).is_some()
        }
        _ => inputs_ok(ctx),
    }
}

/// Refused before the first write.
fn unreadable(text: &str) -> Option<Outcome> {
    Some(Outcome {
        stdout: String::new(),
        stderr: format!("error: {text}\n"),
        code: 2,
        emit_event: false,
    })
}

fn handled(name: &str, args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    if name == "work.collect" {
        // The collector reads plugin resources and redacts each report field itself.
        if !super::rust28b2_collect::own_inputs_ok(ctx) {
            return None;
        }
        if inputs_ok(ctx) {
            let terms = ctx.say_terms()?;
            if let Some(error) = work_collect(ctx) {
                return super::said(error, &terms, super::Said::One);
            }
        }
        return super::rust28b2_collect::work_collect(ctx);
    }
    if name == "day.run" {
        if let Some(stop) = ctx.refused_plugin(name) {
            return Some(stop);
        }
    }
    let ready = ready_for(name, ctx);
    if !ready || !event_version_ok() {
        return None;
    }
    let terms = ctx.say_terms()?;
    let result = match name {
        "learn.replay.measure" => replay_measure(args, ctx, &terms),
        "peer.status" => peer_status(args, ctx),
        "day.run" => day_run(ctx)
            .or_else(|| super::rust28b::day::run::day_run(args, ctx))
            .or_else(|| {
                if ctx.plugins_present() {
                    None
                } else {
                    super::rust15::day_run(args, ctx)
                }
            }),
        // `indie` is personal-only: Python's `machine.guard` answers first.
        "indie.run" if super::rust19::corporate(ctx) == Some(true) => {
            super::rust19::role_error(ctx, name)
        }
        // A role file this cannot read stays with Python, before any write (#849).
        "indie.run" if !super::rust19::personal(ctx) => None,
        "indie.run" => indie_run(ctx).or_else(|| super::rust28b2_indie::usual(args, ctx, &terms)),
        _ => None,
    }?;
    if name == "day.run" && result.code == 0 {
        start_weekly_maintenance(ctx);
    }
    if result.code == 0
        && args.flag("json")
        && matches!(name, "peer.status" | "day.run" | "indie.run")
    {
        return Some(result);
    }
    // The whole text at once: a term can span lines.
    super::said(result, &terms, super::Said::One)
}

/// #1167: a work session starts the weekly Mac pass of the dotfiles, when the
/// owner asks for it. The command keeps its own seven-day record and lock, and
/// checks the machine profile, so careerbrew only starts it. Nothing waits for
/// it, and no failure reaches the session. Its own process group keeps it
/// alive when the session's group ends.
fn start_weekly_maintenance(ctx: &Ctx) {
    use std::os::unix::process::CommandExt;
    use std::process::Stdio;
    let asked = careerbrew_vault::transfer::Context::from_env()
        .ok()
        .and_then(|vault| careerbrew_vault::settings::read_settings(&vault.store()).ok())
        .is_some_and(|saved| {
            matches!(&saved, Canon::Map(rows) if rows.iter().any(|(key, value)| {
                matches!(key, Canon::Str(key) if key == "work_weekly_maintenance")
                    && matches!(value, Canon::Bool(true))
            }))
        });
    if !asked || !super::rust19::personal(ctx) {
        return;
    }
    // A missing command is no error: most machines have no dotfiles.
    let _ = Command::new("dotfiles")
        .args(["maintenance", "work-session"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn();
}

pub(super) fn absent(path: &Path) -> bool {
    matches!(
        std::fs::symlink_metadata(path),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound
    )
}

fn done(stdout: String, code: i32) -> Option<Outcome> {
    Some(Outcome {
        stdout,
        stderr: String::new(),
        code,
        emit_event: true,
    })
}

fn int(n: usize) -> Canon {
    Canon::Int(n.into())
}

/// Text that Python's `str.splitlines` and `str.strip` read the same way as
/// a split on `\n` and an ASCII trim: printable ASCII and tabs only.
fn plain_lines(text: &str) -> Option<Vec<&str>> {
    if !text
        .chars()
        .all(|c| c == '\n' || c == '\t' || (' '..='~').contains(&c))
    {
        return None;
    }
    let body = text.strip_suffix('\n').unwrap_or(text);
    Some(if body.is_empty() {
        Vec::new()
    } else {
        body.split('\n').collect()
    })
}

/// `git <args>` from `PATH`, as `subprocess.run(["git", ...])`: stdout on
/// exit 0, None on any failure (Python's callers then differ by caller).
fn git(args: &[&str], strip_git_env: bool) -> Option<Result<String, ()>> {
    let mut cmd = Command::new("git");
    cmd.args(args);
    if strip_git_env {
        for (key, _) in std::env::vars_os() {
            if key.to_string_lossy().starts_with("GIT_") {
                cmd.env_remove(key);
            }
        }
    }
    cmd.env("GIT_OPTIONAL_LOCKS", "0");
    let out = cmd.output().ok()?;
    let text = String::from_utf8(out.stdout).ok()?;
    Some(if out.status.success() {
        Ok(text)
    } else {
        Err(())
    })
}

/// `replay.PY_TEST.search(path)`: a test file under `test/` or `tests/`,
/// `test_*.py`, or `*_test.py` (each after the start or a `/`).
fn py_test(path: &str) -> bool {
    let starts = std::iter::once(0).chain(path.match_indices('/').map(|(i, _)| i + 1));
    for start in starts {
        let rest = &path[start..];
        for prefix in ["test/", "tests/"] {
            if let Some(tail) = rest.strip_prefix(prefix) {
                if tail.len() >= 4 && tail.ends_with(".py") {
                    return true;
                }
            }
        }
        if !rest.contains('/') {
            if rest.starts_with("test_") && rest.len() >= 9 && rest.ends_with(".py") {
                return true;
            }
            if rest.len() >= 9 && rest.ends_with("_test.py") {
                return true;
            }
        }
    }
    false
}

/// `replay.PR.search(subject)`: the PR number of a subject ending `(#N)`.
fn pr_number(subject: &str) -> Option<u64> {
    let body = subject.strip_suffix(')')?;
    let at = body.rfind("(#")?;
    let digits = &body[at + 2..];
    if digits.is_empty() || digits.len() > 18 || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok()
}

struct Candidate {
    pr: u64,
    sha: String,
    tests: Vec<String>,
    sources: Vec<String>,
}

/// `replay._git(repo, ...)` with `check=True`: None on a failure (Python
/// raises there).
fn repo_git(repo: &str, args: &[&str]) -> Option<String> {
    let mut all = vec!["-C", repo];
    all.extend_from_slice(args);
    git(&all, false)?.ok()
}

/// `Path(repo).resolve()` for a path that is there, or whose parent is.
fn resolve(repo: &str) -> Option<std::path::PathBuf> {
    match std::fs::canonicalize(repo) {
        Ok(path) => Some(path),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            let path = Path::new(repo);
            let name = path.file_name()?;
            let parent = match path.parent()? {
                parent if parent.as_os_str().is_empty() => Path::new("."),
                parent => parent,
            };
            // A dangling link resolves to its target in Python.
            if std::fs::symlink_metadata(path).is_ok() {
                return None;
            }
            Some(std::fs::canonicalize(parent).ok()?.join(name))
        }
        Err(_) => None,
    }
}

/// The `RuntimeError` text of `replay._git` when the first `git log` fails,
/// or `Some(None)` when it works.
fn log_failure(repo: &str, terms: &[String]) -> Option<Option<String>> {
    let out = Command::new("git")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .args([
            "-C",
            repo,
            "log",
            "--first-parent",
            "--format=%H%x09%s",
            "HEAD",
        ])
        .output()
        .ok()?;
    if out.status.success() {
        return Some(None);
    }
    let name = Path::new(repo).file_name()?.to_str()?;
    let stderr = String::from_utf8(out.stderr).ok()?;
    let stderr = stderr.replace("\r\n", "\n").replace('\r', "\n");
    let stderr = careerbrew_policy::outputs::cut(
        stderr.trim_matches(|c: char| c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c)),
        200,
        terms,
    );
    Some(Some(format!(
        "git log --first-parent failed in {name}: {stderr}"
    )))
}

/// A `--numstat` count: digits, else 0 (`-` for a binary file).
fn count(text: &str) -> Option<u64> {
    if !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit()) {
        if text.len() > 18 {
            return None;
        }
        text.parse().ok()
    } else {
        Some(0)
    }
}

/// `replay._changes`: (path, changed lines, status) in `--numstat` order.
fn changes(repo: &str, sha: &str) -> Option<Vec<(String, u64, String)>> {
    let mut stats: Vec<(String, u64)> = Vec::new();
    let numstat = repo_git(repo, &["show", "--numstat", "--format=", sha])?;
    for line in plain_lines(&numstat)? {
        let mut parts = line.splitn(3, '\t');
        let (add, delete, path) = (parts.next()?, parts.next()?, parts.next()?);
        let n = count(add)? + count(delete)?;
        match stats.iter_mut().find(|(p, _)| p == path) {
            Some(row) => row.1 = n,
            None => stats.push((path.to_owned(), n)),
        }
    }
    let mut status: Vec<(String, String)> = Vec::new();
    let names = repo_git(
        repo,
        &["show", "--name-status", "--format=", "--no-renames", sha],
    )?;
    for line in plain_lines(&names)? {
        if let Some((code, path)) = line.split_once('\t') {
            match status.iter_mut().find(|(p, _)| p == path) {
                Some(row) => row.1 = code.to_owned(),
                None => status.push((path.to_owned(), code.to_owned())),
            }
        }
    }
    Some(
        stats
            .into_iter()
            .map(|(p, n)| {
                let code = status
                    .iter()
                    .find(|(q, _)| *q == p)
                    .map_or_else(|| "M".to_owned(), |(_, c)| c.clone());
                (p, n, code)
            })
            .collect(),
    )
}

/// `replay.candidates(repo, limit)`.
fn candidates(repo: &str, limit: i64) -> Option<Vec<Candidate>> {
    let log = repo_git(
        repo,
        &["log", "--first-parent", "--format=%H%x09%s", "HEAD"],
    )?;
    let mut out = Vec::new();
    for line in plain_lines(&log)? {
        let (sha, subject) = line.split_once('\t').unwrap_or((line, ""));
        let Some(pr) = pr_number(subject) else {
            continue;
        };
        let files = changes(repo, sha)?;
        if files.len() > 12 || files.iter().map(|f| f.1).sum::<u64>() > 500 {
            continue;
        }
        let mut tests: Vec<String> = files
            .iter()
            .filter(|(p, _, s)| py_test(p) && s != "D" && !p.ends_with("conftest.py"))
            .map(|(p, _, _)| p.clone())
            .collect();
        tests.sort();
        let mut sources: Vec<String> = files
            .iter()
            .filter(|(p, _, _)| !tests.contains(p))
            .map(|(p, _, _)| p.clone())
            .collect();
        sources.sort();
        out.push(Candidate {
            pr,
            sha: sha.to_owned(),
            tests,
            sources,
        });
        if out.len() as i64 >= limit {
            break;
        }
    }
    Some(out)
}

/// Python's `str.isspace` for one character.
fn py_space(c: char) -> bool {
    c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c)
}

/// Python's `str.splitlines` boundaries.
fn py_break(c: char) -> bool {
    matches!(
        c,
        '\n' | '\r'
            | '\u{b}'
            | '\u{c}'
            | '\u{1c}'
            | '\u{1d}'
            | '\u{1e}'
            | '\u{85}'
            | '\u{2028}'
            | '\u{2029}'
    )
}

/// The last line of `(stdout + stderr).strip().splitlines()`, or "".
fn last_line(text: &str) -> String {
    let body = text.trim_matches(py_space);
    match body.rfind(py_break) {
        Some(at) => {
            let len = body[at..].chars().next().map_or(1, char::len_utf8);
            body[at + len..].to_owned()
        }
        None => body.to_owned(),
    }
}

/// Python's `text=True` decoding: UTF-8 with universal newlines.
fn decode(bytes: Vec<u8>) -> Option<String> {
    let text = String::from_utf8(bytes).ok()?;
    Some(text.replace("\r\n", "\n").replace('\r', "\n"))
}

/// `replay.TEST_TIMEOUT`: seconds for one test run.
const TEST_TIMEOUT: u64 = 300;

/// `replay._run(folder, cmd)`. None when the run cannot start or its output
/// is not UTF-8 (Python raises there).
fn run_tests(folder: &Path, cmd: &[String], terms: &[String]) -> Option<(bool, String)> {
    run_tests_with_limit(folder, cmd, TEST_TIMEOUT, terms)
}

fn run_tests_with_limit(
    folder: &Path,
    cmd: &[String],
    seconds: u64,
    terms: &[String],
) -> Option<(bool, String)> {
    use std::process::Stdio;
    use std::time::{Duration, Instant};
    let mut command = Command::new(&cmd[0]);
    command
        .args(&cmd[1..])
        .current_dir(folder)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for (key, _) in std::env::vars_os() {
        let key = key.to_string_lossy().into_owned();
        if key.starts_with("CAREERBREW_") && key != "CAREERBREW_NOW" {
            command.env_remove(key);
        }
    }
    let folder_text = folder.to_str()?;
    command.env("PYTHONPATH", format!("{folder_text}/src:{folder_text}"));
    let mut child = command.spawn().ok()?;
    let deadline = Instant::now() + Duration::from_secs(seconds);
    let mut output = [Vec::new(), Vec::new()];
    match replay_output(&mut child, deadline, &mut output) {
        Ok(Some(status)) => {
            let [stdout, stderr] = output;
            let text = decode(stdout)? + &decode(stderr)?;
            Some((
                status.success(),
                last_line(&careerbrew_policy::outputs::redact_union(&text, terms)),
            ))
        }
        result => {
            // A descendant may still hold a pipe after this child exits.
            // The readers have closed. Discard any partial output.
            let _ = child.kill();
            let _ = child.wait();
            result
                .ok()
                .map(|_| (false, format!("timed out after {seconds} s")))
        }
    }
}

/// Drain both pipes without a blocking reader join. A timeout is distinct
/// from an I/O error, which Python would raise.
fn replay_output(
    child: &mut std::process::Child,
    deadline: std::time::Instant,
    output: &mut [Vec<u8>; 2],
) -> std::io::Result<Option<std::process::ExitStatus>> {
    use std::io::{Error, ErrorKind, Read};
    use std::os::fd::AsRawFd;
    use std::time::Instant;

    let mut stdout = child.stdout.take().expect("piped stdout");
    let mut stderr = child.stderr.take().expect("piped stderr");
    let mut polls = [stdout.as_raw_fd(), stderr.as_raw_fd()].map(|fd| libc::pollfd {
        fd,
        events: libc::POLLIN,
        revents: 0,
    });
    let readers: [&mut dyn Read; 2] = [&mut stdout, &mut stderr];
    let mut buffer = [0u8; 16384];
    loop {
        let status = child.try_wait()?;
        if status.is_some() && polls.iter().all(|p| p.fd < 0) {
            return Ok(status);
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Ok(None);
        }
        let wait = remaining.as_millis().clamp(1, 20) as libc::c_int;
        // SAFETY: both entries are writable and the pipes stay open for
        // the whole call. A negative descriptor disables a finished pipe.
        let ready = unsafe { libc::poll(polls.as_mut_ptr(), polls.len() as _, wait) };
        if ready < 0 {
            let error = Error::last_os_error();
            if error.kind() == ErrorKind::Interrupted {
                continue;
            }
            return Err(error);
        }
        for (i, poll) in polls.iter_mut().enumerate() {
            if poll.revents == 0 {
                continue;
            }
            // A hangup can accompany unread bytes. Read once per ready
            // pipe so continuous output cannot delay the deadline check.
            match readers[i].read(&mut buffer) {
                Ok(0) => poll.fd = -1,
                Ok(n) => output[i].extend_from_slice(&buffer[..n]),
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(e) => return Err(e),
            }
        }
    }
}

/// A fresh private folder, as `tempfile.TemporaryDirectory`; removed on drop.
struct TempDir(std::path::PathBuf);

impl TempDir {
    fn new() -> Option<Self> {
        use std::os::unix::fs::DirBuilderExt;
        let base = std::env::temp_dir();
        for attempt in 0..100u32 {
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .ok()?
                .subsec_nanos();
            let path = base.join(format!(
                "careerbrew-replay-{}-{nanos:x}-{attempt}",
                std::process::id()
            ));
            if std::fs::DirBuilder::new().mode(0o700).create(&path).is_ok() {
                return Some(Self(path));
            }
        }
        None
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// `replay._clone`: a shared clone at `parent` with only the PR's tests.
fn clone_at(repo: &str, dest: &Path, parent: &str, sha: &str, tests: &[String]) -> Option<()> {
    let dest_text = dest.to_str()?;
    git(
        &["clone", "-q", "--shared", "--no-checkout", repo, dest_text],
        false,
    )?
    .ok()?;
    repo_git(dest_text, &["checkout", "-q", "--detach", parent])?;
    let mut args = vec!["checkout", sha, "--"];
    args.extend(tests.iter().map(String::as_str));
    repo_git(dest_text, &args)?;
    Some(())
}

/// True when `replay.runnable` reaches the test runs.
fn runs_tests(c: &Candidate) -> bool {
    !c.tests.is_empty() && c.sources.iter().any(|s| !s.ends_with(".md"))
}

/// `replay.runnable`: (runnable, why). None refuses (a git step failed).
fn runnable(repo: &str, c: &Candidate, python: &str, terms: &[String]) -> Option<(bool, String)> {
    if c.tests.is_empty() {
        return Some((false, "no Python test file".into()));
    }
    if !runs_tests(c) {
        return Some((false, "only docs changed besides the tests".into()));
    }
    let parent_out = repo_git(repo, &["rev-parse", &format!("{}^", c.sha)])?;
    let parent = parent_out.trim_matches(py_space);
    let tmp = TempDir::new()?;
    let dest = tmp.0.join("clone");
    clone_at(repo, &dest, parent, &c.sha, &c.tests)?;
    let mut cmd: Vec<String> = [
        python,
        "-m",
        "pytest",
        "-q",
        "-x",
        "-p",
        "no:cacheprovider",
        "-p",
        "no:xdist",
    ]
    .iter()
    .map(|s| (*s).to_owned())
    .collect();
    cmd.extend(c.tests.iter().cloned());
    let (before, _) = run_tests(&dest, &cmd, terms)?;
    if before {
        return Some((false, "the tests already pass before the PR".into()));
    }
    repo_git(dest.to_str()?, &["checkout", "-q", "--detach", &c.sha])?;
    let (after, last) = run_tests(&dest, &cmd, terms)?;
    Some(if after {
        (true, "fails before, passes after".into())
    } else {
        let cut = careerbrew_policy::outputs::cut(&last, 80, terms);
        (false, format!("the tests fail on the PR itself: {cut}"))
    })
}

/// `repr(float)` for a share in [0, 1].
fn share_repr(x: f64) -> Option<String> {
    if !(0.0..=1.0).contains(&x) {
        return None;
    }
    let text = format!("{x}");
    Some(if text.contains('.') {
        text
    } else {
        text + ".0"
    })
}

/// `learn replay measure`: `replay.measure`, with every git step, clone and
/// test run done here. The first git log error is printed with plugin terms
/// redacted. A `~user` repo, later git failure or invalid
/// UTF-8 in test output is refused before any event.
fn replay_measure(args: &Parsed, ctx: &Ctx, terms: &[String]) -> Option<Outcome> {
    let repo = args.text("repo")?;
    // `Path(repo).expanduser()`; another user's folder stays refused.
    let repo = match repo.strip_prefix('~') {
        Some(rest) if rest.is_empty() || rest.starts_with('/') => {
            format!("{}{rest}", std::env::var("HOME").ok()?)
        }
        Some(_) => return None,
        None => repo.to_owned(),
    };
    let resolved = resolve(&repo)?;
    let resolved = resolved.to_str()?;
    if let Some(message) = log_failure(resolved, terms)? {
        return Some(cli_error(ctx, "learn.replay", "runtimeerror", &message));
    }
    let limit = args.int("limit").unwrap_or(50);
    let found = candidates(resolved, limit)?;
    let python = if found.iter().any(runs_tests) {
        match careerbrew_learn::replay::test_python(Path::new(resolved), args.text("python")) {
            Ok(python) => python,
            Err(error) => {
                return Some(cli_error(ctx, "learn.replay", "valueerror", &error.message))
            }
        }
    } else {
        String::new()
    };
    let mut rows: Vec<(u64, bool, String)> = Vec::new();
    for c in &found {
        let (ok, why) = runnable(resolved, c, &python, terms)?;
        rows.push((c.pr, ok, why));
    }
    let good = rows.iter().filter(|r| r.1).count();
    let share = if rows.is_empty() {
        None
    } else {
        Some(super::rust28f::py_round(good as f64 / rows.len() as f64, 3))
    };
    let share_text = match share {
        None => "None".to_owned(),
        Some(x) => share_repr(x)?,
    };
    // `share or 0`: a 0.0 share is logged as the int 0.
    let share_event = match share {
        Some(x) if x != 0.0 => Canon::Float(x),
        _ => int(0),
    };
    let _ = careerbrew_feed::emit(
        &ctx.root,
        "learn.replay",
        vec![
            ("action", Canon::Str("measure".into())),
            ("prs", int(rows.len())),
            ("share", share_event),
        ],
    );
    let mut stdout = String::new();
    if args.flag("json") {
        let share_json = if share.is_some() {
            share_text.clone()
        } else {
            "null".to_owned()
        };
        stdout.push_str(&format!(
            "{{\n  \"prs\": {},\n  \"runnable\": {good},\n  \"share\": {share_json},\n  \"rows\": ",
            rows.len()
        ));
        if rows.is_empty() {
            stdout.push_str("[]");
        } else {
            stdout.push('[');
            for (i, (pr, ok, why)) in rows.iter().enumerate() {
                if i > 0 {
                    stdout.push(',');
                }
                stdout.push_str(&format!(
                    "\n    {{\n      \"pr\": {pr},\n      \"runnable\": {ok},\n      \"why\": "
                ));
                crate::render::py_string(why, &mut stdout);
                stdout.push_str("\n    }");
            }
            stdout.push_str("\n  ]");
        }
        stdout.push_str("\n}\n");
    } else {
        for (pr, ok, why) in &rows {
            let mark = if *ok { "yes" } else { "no " };
            stdout.push_str(&format!("  #{pr:<5} {mark}  {why}\n"));
        }
        stdout.push_str(&format!(
            "replay coverage: {good}/{} small PRs make a runnable task ({share_text})\n",
            rows.len()
        ));
    }
    done(stdout, 0)
}

struct Side {
    name: &'static str,
    skill: &'static str,
    sources: &'static [&'static str],
    persona: &'static str,
    metrics: &'static [&'static str],
}

/// `peers.SIDES`, in its order.
const SIDES: [Side; 2] = [
    Side {
        name: "indie",
        skill: "skills/careerbrew-indie",
        sources: &["skills/careerbrew-indie", "crates/cbcli/src/steps/rust28b2_indie.rs"],
        persona: "the founder: bold, picks the bet that pays back, cuts what does not, counts outcomes per agent-hour",
        metrics: &["hours_per_outcome", "asks_per_outcome", "outcomes_per_week"],
    },
    Side {
        name: "work",
        skill: "skills/careerbrew-work-day",
        sources: &["commands/work.md", "skills/careerbrew-work-day", "crates/workday"],
        persona: "the operator: careful, proves each step, keeps every promise, counts failed and blocked steps",
        metrics: &["step_fail_rate", "step_blocked_rate", "step_minutes"],
    },
];

fn side(name: &str) -> Option<&'static Side> {
    SIDES.iter().find(|s| s.name == name)
}

fn peer_of(name: &str) -> &'static Side {
    if name == "indie" {
        &SIDES[1]
    } else {
        &SIDES[0]
    }
}

/// `peers.read_lessons`: (own lesson ids, verdicts by id, marker).
type Lessons = (Vec<String>, Vec<(String, String)>, String);

fn read_lessons(root: &Path, s: &Side) -> Option<Lessons> {
    let path = root.join(s.skill).join("LESSONS.md");
    let text = match std::fs::read(&path) {
        Ok(bytes) => String::from_utf8(bytes).ok()?,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(_) => return None,
    };
    let mut own: Vec<String> = Vec::new();
    let mut verdicts: Vec<(String, String)> = Vec::new();
    let mut mark = String::new();
    for raw in plain_lines(&text)? {
        let line = raw.trim_matches(|c: char| c == ' ' || c == '\t');
        if let Some(rest) = line.strip_prefix("Peer source reviewed at: ") {
            let hex = rest.trim_end_matches([' ', '\t']);
            if (7..=40).contains(&hex.len())
                && hex
                    .bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
            {
                mark = hex.to_owned();
            }
        }
        let Some(rest) = line.strip_prefix("- [L-") else {
            continue;
        };
        let Some((id_tail, after)) = rest.split_once(']') else {
            continue;
        };
        let Some((owner, num)) = id_tail.split_once('-') else {
            continue;
        };
        if !(owner == "indie" || owner == "work")
            || num.is_empty()
            || !num.bytes().all(|b| b.is_ascii_digit())
        {
            continue;
        }
        let id = format!("L-{id_tail}");
        let text = after.trim_start_matches([' ', '\t']);
        if owner == s.name {
            if !own.contains(&id) {
                own.push(id);
            }
        } else {
            let word = text
                .split(':')
                .next()
                .unwrap_or("")
                .trim_matches([' ', '\t'])
                .to_ascii_lowercase();
            if ["adopted", "declined", "trial"].contains(&word.as_str()) {
                match verdicts.iter_mut().find(|(k, _)| *k == id) {
                    Some(entry) => entry.1 = word,
                    None => verdicts.push((id, word)),
                }
            }
        }
    }
    Some((own, verdicts, mark))
}

/// `indie.git_out`: stripped stdout on exit 0, else "". A tool that cannot
/// start refuses (Python also reads it as "", but a fake never fails so).
pub(super) fn git_out(root: &str, args: &[&str]) -> Option<String> {
    let mut all = vec!["-C", root];
    all.extend_from_slice(args);
    Some(match git(&all, true)? {
        Ok(text) => text.trim().to_owned(),
        Err(()) => String::new(),
    })
}

fn json_list(items: &[String]) -> String {
    let mut out = String::from("[");
    for (i, item) in items.iter().enumerate() {
        if i > 0 {
            out.push_str(", ");
        }
        crate::render::py_string(item, &mut out);
    }
    out.push(']');
    out
}

/// `peer status` (`peers.status` per asked side). Served for every usual
/// run: the lessons of `CAREERBREW_PEER_ROOT` or of this checkout, a known,
/// unknown or missing review marker (the 30-day window), an open trial, the
/// work-day history and the indie bets (each bet's `git log`). It refuses a
/// value Python would raise on or print differently: a lessons file that is
/// not plain text, a record with a missing key or an odd type, a day that is
/// not `YYYY-MM-DD`, or a commit stamp `fromisoformat` could read otherwise.
/// `peers.root()`.
fn peer_root() -> Option<String> {
    Some(match std::env::var("CAREERBREW_PEER_ROOT") {
        Ok(root) if root.is_empty() => super::unowned::repo_root()?.to_str()?.to_owned(),
        Ok(root) if root.starts_with('/') => root,
        Ok(_) => return None,
        Err(std::env::VarError::NotPresent) => super::unowned::repo_root()?.to_str()?.to_owned(),
        Err(_) => return None,
    })
}

/// `peers.measure(side, metric, days)`: the value of one metric.
pub(super) fn measure(ctx: &Ctx, side_name: &str, metric: &str, days: i64) -> Option<Option<f64>> {
    let at = careerbrew_feed::now();
    let values = if side_name == "work" {
        work_metrics(ctx, at.date_naive(), days)?
    } else {
        indie_metrics(ctx, at, days)?
    };
    let index = side(side_name)?.metrics.iter().position(|m| *m == metric)?;
    Some(values[index])
}

/// The number for the next lesson of a side: one past its highest.
pub(super) fn next_lesson(side_name: &str) -> Option<u64> {
    let (own, _, _) = read_lessons(Path::new(&peer_root()?), side(side_name)?)?;
    let mut top = 0;
    for id in own {
        top = top.max(id.rsplit_once('-')?.1.parse::<u64>().ok()?);
    }
    top.checked_add(1)
}

fn peer_status(args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    let root = peer_root()?;
    let context = careerbrew_vault::transfer::Context::from_env().ok()?;
    let store = context.store();
    let experiments = if absent(&ctx.root.join("peer/experiments.jsonl")) {
        Vec::new()
    } else {
        store
            .read_jsonl(&ctx.root.join("peer/experiments.jsonl"), false)
            .ok()?
    };
    let at = careerbrew_feed::now();
    // Each side's numbers do not change between the two sides' reads.
    let work = work_metrics(ctx, at.date_naive(), 14)?;
    let indie = indie_metrics(ctx, at, 14)?;
    let numbers = |s: &Side| -> String {
        let values = if s.name == "work" { &work } else { &indie };
        let parts: Vec<String> = s
            .metrics
            .iter()
            .zip(values.iter())
            .map(|(m, v)| match v {
                Some(v) => format!("\"{m}\": {}", careerbrew_career::py::float_repr(*v)),
                None => format!("\"{m}\": null"),
            })
            .collect();
        format!("{{{}}}", parts.join(", "))
    };
    let asked: Vec<&Side> = match args.text("side") {
        Some(name) => vec![side(name)?],
        None => SIDES.iter().collect(),
    };
    let mut rows: Vec<String> = Vec::new();
    let mut text = String::new();
    let mut events: Vec<(usize, usize, usize)> = Vec::new();
    for s in asked {
        let peer = peer_of(s.name);
        let (_, verdicts, mark) = read_lessons(Path::new(&root), s)?;
        let (theirs, _, _) = read_lessons(Path::new(&root), peer)?;
        // `peers._known`, asked by `status` and again by `_peer_commits`.
        let mut mark = mark;
        if !mark.is_empty() {
            let probe = format!("{mark}^{{commit}}");
            if git_out(&root, &["rev-parse", "--verify", "--quiet", &probe])?.is_empty() {
                mark.clear();
            } else {
                git_out(&root, &["rev-parse", "--verify", "--quiet", &probe])?;
            }
        }
        let unreviewed: Vec<String> = theirs
            .into_iter()
            .filter(|k| !verdicts.iter().any(|(v, _)| v == k))
            .collect();
        let since = py_iso(&(at - chrono::Duration::days(30)));
        let span: Vec<String> = if mark.is_empty() {
            vec![format!("--since={since}"), "HEAD".into()]
        } else {
            vec![format!("{mark}..HEAD")]
        };
        let mut log_args = vec!["log", "--format=%h"];
        log_args.extend(span.iter().map(String::as_str));
        log_args.push("--");
        log_args.extend_from_slice(peer.sources);
        let commits: Vec<String> = git_out(&root, &log_args)?
            .split_ascii_whitespace()
            .map(str::to_owned)
            .collect();
        let trial = open_trial(&experiments, s.name)?;
        let mut todo: Vec<String> = Vec::new();
        if let Some(t) = &trial {
            todo.push(format!(
                "finish trial {} first: careerbrew peer experiment --side {} --close",
                t.id, s.name
            ));
        } else if let Some(first) = unreviewed.first() {
            todo.push(format!(
                "read {first} in {}/LESSONS.md; trial it (careerbrew peer experiment --side {} --start '<change>' --metric <metric> --lesson {first}) or write a declined line with the reason",
                peer.skill, s.name
            ));
        }
        if !commits.is_empty() {
            let shown = if mark.is_empty() {
                "--since=30.days".to_owned()
            } else {
                format!("{mark}..HEAD")
            };
            todo.push(format!(
                "read the {} peer commit(s) (git log {shown} -- {}), then move the marker line in {}/LESSONS.md",
                commits.len(),
                peer.sources.join(" "),
                s.skill
            ));
        }
        let count = |word: &str| verdicts.iter().filter(|(_, v)| v == word).count();
        let mut trials: Vec<String> = verdicts
            .iter()
            .filter(|(_, v)| v == "trial")
            .map(|(k, _)| k.clone())
            .collect();
        trials.sort();
        let mut row = String::from("{\"side\": ");
        crate::render::py_string(s.name, &mut row);
        row.push_str(", \"persona\": ");
        crate::render::py_string(s.persona, &mut row);
        row.push_str(", \"peer\": ");
        crate::render::py_string(peer.name, &mut row);
        row.push_str(", \"peer_persona\": ");
        crate::render::py_string(peer.persona, &mut row);
        row.push_str(&format!(
            ", \"unreviewed_lessons\": {}, \"trials\": {}, \"adopted\": {}, \"declined\": {}, \"peer_commits\": {}, \"reviewed_at\": ",
            json_list(&unreviewed),
            json_list(&trials),
            count("adopted"),
            count("declined"),
            json_list(&commits)
        ));
        crate::render::py_string(&mark, &mut row);
        row.push_str(", \"open_trial\": ");
        match &trial {
            Some(t) => row.push_str(&t.json),
            None => row.push_str("null"),
        }
        row.push_str(&format!(
            ", \"metrics\": {}, \"peer_metrics\": {}, \"next\": {}}}",
            numbers(s),
            numbers(peer),
            json_list(&todo)
        ));
        rows.push(row);
        text.push_str(&format!("{} ({})\n", s.name, s.persona));
        text.push_str(&format!(
            "  from {}: {} lesson(s) to review, {} source commit(s) since the last review; {} adopted, {} declined; trial: {}\n",
            peer.name,
            unreviewed.len(),
            commits.len(),
            count("adopted"),
            count("declined"),
            trial.as_ref().map_or("none", |t| t.id.as_str())
        ));
        for line in &todo {
            text.push_str(&format!("  next: {line}\n"));
        }
        events.push((
            unreviewed.len(),
            commits.len(),
            usize::from(trial.is_some()),
        ));
    }
    for (unreviewed, commits, trials) in events {
        let _ = careerbrew_feed::emit(
            &ctx.root,
            "peer.status",
            vec![
                ("unreviewed", int(unreviewed)),
                ("commits", int(commits)),
                ("trials", int(trials)),
            ],
        );
    }
    let stdout = if args.flag("json") {
        format!("{{\"sides\": [{}]}}\n", rows.join(", "))
    } else {
        text
    };
    done(stdout, 0)
}

/// `datetime.isoformat()`: microseconds only when there are any.
pub(super) fn py_iso(at: &chrono::DateTime<chrono::FixedOffset>) -> String {
    use chrono::Timelike;
    if at.nanosecond() / 1000 == 0 {
        at.format("%Y-%m-%dT%H:%M:%S%:z").to_string()
    } else {
        at.format("%Y-%m-%dT%H:%M:%S%.6f%:z").to_string()
    }
}

pub(super) fn key<'a>(map: &'a Canon, name: &str) -> Option<&'a Canon> {
    let Canon::Map(pairs) = map else {
        return None;
    };
    pairs
        .iter()
        .rev()
        .find(|(k, _)| matches!(k, Canon::Str(k) if k == name))
        .map(|(_, v)| v)
}

/// Python's truth value of a JSON value.
pub(super) fn truthy(value: &Canon) -> bool {
    match value {
        Canon::Null => false,
        Canon::Bool(b) => *b,
        Canon::Int(n) => *n != 0.into(),
        Canon::Float(f) => *f != 0.0,
        Canon::Str(s) | Canon::Date(s) | Canon::DateTime(s) => !s.is_empty(),
        Canon::List(items) => !items.is_empty(),
        Canon::Map(pairs) => !pairs.is_empty(),
    }
}

/// Text `say` and `json.dumps` print the same way natively.
fn plain_text(value: &Canon) -> Option<&str> {
    match value {
        Canon::Str(text) if text.chars().all(|c| (' '..='~').contains(&c)) => Some(text),
        _ => None,
    }
}

struct Trial {
    id: String,
    json: String,
}

/// `peers.open_experiment(side)`: the first row of this side not closed.
fn open_trial(rows: &[Canon], side: &str) -> Option<Option<Trial>> {
    for row in rows {
        let Canon::Str(owner) = key(row, "side")? else {
            return None;
        };
        if owner != side || key(row, "closed").is_some_and(truthy) {
            continue;
        }
        let mut json = String::from("{");
        for (i, name) in ["id", "metric", "lesson", "started"].iter().enumerate() {
            if i > 0 {
                json.push_str(", ");
            }
            json.push_str(&format!("\"{name}\": "));
            crate::render::py_string(plain_text(key(row, name)?)?, &mut json);
        }
        json.push_str(", \"baseline\": ");
        match key(row, "baseline")? {
            Canon::Null => json.push_str("null"),
            Canon::Int(n) => json.push_str(&n.to_string()),
            Canon::Float(f) if f.is_finite() => {
                json.push_str(&careerbrew_career::py::float_repr(*f));
            }
            _ => return None,
        }
        json.push('}');
        let id = plain_text(key(row, "id")?)?.to_owned();
        return Some(Some(Trial { id, json }));
    }
    Some(None)
}

/// A JSON int as i64, never a bool.
pub(super) fn small_int(value: &Canon) -> Option<i64> {
    match value {
        Canon::Int(n) => i64::try_from(n.clone()).ok().filter(|n| n.abs() < 1 << 50),
        _ => None,
    }
}

/// `peers.measure("work", m, days)` for each work metric, from
/// `timing.summary(today, days)`.
fn work_metrics(ctx: &Ctx, today: chrono::NaiveDate, days: i64) -> Option<[Option<f64>; 3]> {
    let path = ctx.root.join("day/work-history.json");
    let data = if absent(&path) {
        Canon::Map(Vec::new())
    } else {
        let context = careerbrew_vault::transfer::Context::from_env().ok()?;
        context
            .store()
            .read_json(&path, Canon::Map(Vec::new()), false)
            .ok()?
    };
    let since = (today - chrono::Duration::days(days - 1))
        .format("%Y-%m-%d")
        .to_string();
    let until = today.format("%Y-%m-%d").to_string();
    // step -> (runs, failed, blocked, done seconds)
    let mut per: Vec<(String, usize, usize, usize, Vec<i64>)> = Vec::new();
    if let Some(Canon::Map(days)) = key(&data, "days") {
        for (day, value) in days {
            let Canon::Str(day) = day else {
                return None;
            };
            let Canon::Map(entries) = value else {
                continue;
            };
            if !(since.as_str() <= day.as_str() && day.as_str() <= until.as_str()) {
                continue;
            }
            for (step, entry) in entries {
                let Canon::Str(step) = step else {
                    return None;
                };
                if !matches!(entry, Canon::Map(_)) {
                    continue;
                }
                let status = match key(entry, "status") {
                    Some(Canon::Str(s)) => s.as_str(),
                    _ => "",
                };
                let seconds = match key(entry, "seconds") {
                    None => None,
                    Some(Canon::Bool(_)) => return None,
                    Some(value @ Canon::Int(_)) => Some(small_int(value)?),
                    Some(_) => None,
                };
                let at = match per.iter().position(|p| p.0 == *step) {
                    Some(at) => at,
                    None => {
                        per.push((step.clone(), 0, 0, 0, Vec::new()));
                        per.len() - 1
                    }
                };
                let p = &mut per[at];
                p.1 += 1;
                match status {
                    "failed" => p.2 += 1,
                    "blocked" => p.3 += 1,
                    "done" => {
                        if let Some(s) = seconds {
                            p.4.push(s);
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    let runs: usize = per.iter().map(|p| p.1).sum();
    if runs == 0 {
        return Some([None, None, None]);
    }
    let rate = |n: usize| careerbrew_career::py::round(n as f64 / runs as f64, 3);
    let failed = rate(per.iter().map(|p| p.2).sum());
    let blocked = rate(per.iter().map(|p| p.3).sum());
    let mut took: Vec<i64> = Vec::new();
    for p in &mut per {
        if p.4.is_empty() {
            continue;
        }
        p.4.sort_unstable();
        let n = p.4.len();
        // `int(statistics.median(times))`: the mean of the two middle
        // values is a float, truncated toward zero.
        took.push(if n % 2 == 1 {
            p.4[n / 2]
        } else {
            ((p.4[n / 2 - 1] + p.4[n / 2]) as f64 / 2.0).trunc() as i64
        });
    }
    let minutes = if took.is_empty() {
        None
    } else {
        let sum: i64 = took.iter().sum();
        Some(careerbrew_career::py::round(
            sum as f64 / took.len() as f64 / 60.0,
            2,
        ))
    };
    Some([Some(failed), Some(blocked), minutes])
}

/// `indie.OUTCOME`: `^(feat|fix|perf)(\([^)]*\))?!?:`.
pub(super) fn outcome_subject(subject: &str) -> bool {
    let Some(rest) = ["feat", "fix", "perf"]
        .iter()
        .find_map(|word| subject.strip_prefix(word))
    else {
        return false;
    };
    let rest = match rest.strip_prefix('(') {
        Some(inner) => match inner.find(')') {
            Some(end) => &inner[end + 1..],
            None => return false,
        },
        None => rest,
    };
    let rest = rest.strip_prefix('!').unwrap_or(rest);
    rest.starts_with(':')
}

/// A strict `%cI` stamp (`YYYY-MM-DDTHH:MM:SS+HH:MM` or `Z`) as a local date.
fn local_day(stamp: &str, zone: chrono_tz::Tz) -> Option<String> {
    if stamp.len() < 20 || !stamp.is_ascii() || stamp.as_bytes()[10] != b'T' {
        return None;
    }
    let at = careerbrew_vault::clock::aware_at(stamp)?;
    Some(at.with_timezone(&zone).format("%Y-%m-%d").to_string())
}

/// `peers.measure("indie", m, window)` for each indie metric: the live bets,
/// each one's outcome commits in the window, and the logged days.
fn indie_metrics(
    ctx: &Ctx,
    at: chrono::DateTime<chrono::FixedOffset>,
    window: i64,
) -> Option<[Option<f64>; 3]> {
    let context = careerbrew_vault::transfer::Context::from_env().ok()?;
    let store = context.store();
    let bets_path = ctx.root.join("indie/bets.yaml");
    let bets = if absent(&bets_path) {
        Canon::Null
    } else {
        store
            .read_yaml(&bets_path, Canon::Map(Vec::new()), false)
            .ok()?
    };
    // `(read_yaml(...) or {}).get("bets", {})`, then `.items()`.
    let bets = if !truthy(&bets) {
        Vec::new()
    } else {
        match (&bets, key(&bets, "bets")) {
            (Canon::Map(_), None) => Vec::new(),
            (Canon::Map(_), Some(Canon::Map(pairs))) => pairs.clone(),
            _ => return None,
        }
    };
    let since = at - chrono::Duration::days(window);
    let since_iso = py_iso(&since);
    let since_day = since.date_naive().format("%Y-%m-%d").to_string();
    let zone = careerbrew_feed::local_zone();
    // bet id -> local days of its outcome commits
    let mut live: Vec<(String, Vec<String>)> = Vec::new();
    for (ident, bet) in &bets {
        let Canon::Str(ident) = ident else {
            return None;
        };
        if !matches!(bet, Canon::Map(_)) {
            return None;
        }
        if matches!(key(bet, "state")?, Canon::Str(s) if s == "killed") {
            continue;
        }
        let Canon::Str(path) = key(bet, "path")? else {
            return None;
        };
        if path.is_empty() || path.contains('\0') {
            return None;
        }
        if !Path::new(path).is_dir() {
            continue;
        }
        let reference = git_out(
            path,
            &["symbolic-ref", "--short", "refs/remotes/origin/HEAD"],
        )?;
        let reference = if reference.is_empty() {
            "HEAD".to_owned()
        } else {
            reference
        };
        let since_arg = format!("--since={since_iso}");
        let out = git_out(
            path,
            &[
                "log",
                "--first-parent",
                &reference,
                &since_arg,
                "--format=%cI%x09%s",
            ],
        )?;
        let mut days = Vec::new();
        for line in out.lines() {
            let Some((stamp, subject)) = line.split_once('\t') else {
                continue;
            };
            if outcome_subject(subject) {
                days.push(local_day(stamp, zone)?);
            }
        }
        live.retain(|(k, _)| k != ident);
        live.push((ident.clone(), days));
    }
    let outcomes: usize = live.iter().map(|(_, d)| d.len()).sum();
    let per_week = (!live.is_empty())
        .then(|| careerbrew_career::py::round(outcomes as f64 * 7.0 / window as f64, 2));
    let days_path = ctx.root.join("indie/days.jsonl");
    let rows = if absent(&days_path) {
        Vec::new()
    } else {
        store.read_jsonl(&days_path, false).ok()?
    };
    let mut kept: Vec<&Canon> = Vec::new();
    for row in &rows {
        let bet = key(row, "bet")?;
        let in_live = match bet {
            Canon::Str(b) => live.iter().any(|(k, _)| k == b),
            Canon::List(_) | Canon::Map(_) => return None,
            _ => false,
        };
        if !in_live {
            continue;
        }
        let Canon::Str(day) = key(row, "day")? else {
            return None;
        };
        if chrono::NaiveDate::parse_from_str(day, "%Y-%m-%d")
            .ok()?
            .format("%Y-%m-%d")
            .to_string()
            != *day
        {
            return None;
        }
        if day.as_str() > since_day.as_str() {
            kept.push(row);
        }
    }
    let logged = |bet: &str, day: &str| {
        kept.iter().any(|r| {
            matches!(key(r, "bet"), Some(Canon::Str(b)) if b == bet)
                && matches!(key(r, "day"), Some(Canon::Str(d)) if d == day)
        })
    };
    let counted: usize = live
        .iter()
        .map(|(k, days)| days.iter().filter(|d| logged(k, d)).count())
        .sum();
    let ratio = |field: &str, default: bool| -> Option<Option<f64>> {
        if kept.is_empty() || counted == 0 {
            return Some(None);
        }
        // `sum(...)`: exact while every value is an int, then floats.
        let mut whole: i64 = 0;
        let mut float: Option<f64> = None;
        for row in &kept {
            let value = match key(row, field) {
                None if default => Canon::Int(0.into()),
                None => return None,
                Some(value) => value.clone(),
            };
            match (&value, float) {
                (Canon::Int(_), None) => whole = whole.checked_add(small_int(&value)?)?,
                (Canon::Int(_), Some(f)) => float = Some(f + small_int(&value)? as f64),
                (Canon::Float(x), None) if x.is_finite() => float = Some(whole as f64 + x),
                (Canon::Float(x), Some(f)) if x.is_finite() => float = Some(f + x),
                _ => return None,
            }
        }
        let total = match float {
            Some(f) => f / counted as f64,
            None => {
                if whole.abs() >= 1 << 50 {
                    return None;
                }
                whole as f64 / counted as f64
            }
        };
        Some(Some(careerbrew_career::py::round(total, 2)))
    };
    Some([ratio("hours", false)?, ratio("asks", true)?, per_week])
}

/// `day run`: served only when the `work_steps` setting is neither empty
/// nor a list, so `steps.validate` raises before any checkout, plugin or
/// status read: `_workday_fail` prints the error and exits 2.
fn day_run(ctx: &Ctx) -> Option<Outcome> {
    let settings = read_yaml(&ctx.root, "settings.yaml")?;
    match get(&settings, "work_steps")? {
        Canon::Null | Canon::List(_) => return None,
        Canon::Str(text) if text.is_empty() => return None,
        _ => {}
    }
    done(
        "error: work_steps from settings must be a list of step names (breaks US-94)\n".to_owned(),
        2,
    )
}

/// `indie run`: served when no bet and no indie record exists, every
/// `indie_roots` folder is absent (the scan finds nothing and writes
/// nothing), and `work_session_cap` is a word `int()` refuses: `rank` then
/// raises `ValueError` after the scan's event row.
fn indie_run(ctx: &Ctx) -> Option<Outcome> {
    if !absent(&ctx.root.join("indie")) {
        return None;
    }
    let settings = read_yaml(&ctx.root, "settings.yaml")?;
    let Some(Canon::Str(cap)) = get(&settings, "work_session_cap") else {
        return None;
    };
    if cap.is_empty() || !cap.bytes().all(|b| b.is_ascii_alphabetic()) {
        return None;
    }
    let roots = match get(&settings, "indie_roots") {
        None => "~/apps".to_owned(),
        Some(Canon::Str(text)) => text.clone(),
        Some(_) => return None,
    };
    let home = std::env::var("HOME").ok()?;
    for part in roots.split(',') {
        let part = part.trim_matches(|c: char| c == ' ' || c == '\t');
        if part.is_empty() {
            continue;
        }
        if !part.is_ascii() || part.contains('\n') {
            return None;
        }
        let path = if part == "~" || part.starts_with("~/") {
            format!("{}{}", home.trim_end_matches('/'), &part[1..])
        } else if part.starts_with('/') {
            part.to_owned()
        } else {
            return None;
        };
        if !absent(Path::new(&path)) {
            return None;
        }
    }
    let _ = careerbrew_feed::emit(
        &ctx.root,
        "indie.scan",
        vec![("found", int(0)), ("added", int(0)), ("missing", int(0))],
    );
    Some(cli_error(
        ctx,
        "indie.run",
        "valueerror",
        &format!("invalid literal for int() with base 10: '{cap}'"),
    ))
}

/// `work collect`: served when the first configured source has no `kind`,
/// so `collect` raises `KeyError('kind')` before any source runs or any
/// evidence, page or memory note is written.
fn work_collect(ctx: &Ctx) -> Option<Outcome> {
    for rel in [
        "plugins.lock.json",
        "work/evidence.jsonl",
        "work/connectors.yaml",
    ] {
        if !absent(&ctx.root.join(rel)) {
            return None;
        }
    }
    let sources = read_yaml(&ctx.root, "work/sources.yaml")?;
    let Some(Canon::List(items)) = get(&sources, "sources") else {
        return None;
    };
    if !items.iter().all(|item| matches!(item, Canon::Map(_))) {
        return None;
    }
    if get(items.first()?, "kind").is_some() {
        return None;
    }
    Some(cli_error(ctx, "work.collect", "keyerror", "'kind'"))
}

#[cfg(test)]
mod replay_tests {
    use super::run_tests_with_limit;
    use std::time::{Duration, Instant};

    #[test]
    fn the_deadline_covers_each_inherited_pipe_and_the_child() {
        let dir = tempfile::tempdir().unwrap();
        for script in [
            "echo partial; sleep 4 2>/dev/null & exit 0",
            "echo partial >&2; sleep 4 >/dev/null & exit 0",
            "exec sleep 4 >/dev/null 2>&1",
        ] {
            let cmd = ["/bin/sh".into(), "-c".into(), script.into()];
            let start = Instant::now();
            let got = run_tests_with_limit(dir.path(), &cmd, 1, &[]);
            assert_eq!(got, Some((false, "timed out after 1 s".into())), "{script}");
            assert!(start.elapsed() < Duration::from_secs(3), "{script}");
        }
    }

    #[test]
    fn replay_drains_both_pipes_and_joins_stdout_before_stderr() {
        let dir = tempfile::tempdir().unwrap();
        let cmd = [
            "/bin/sh".into(),
            "-c".into(),
            "echo last >&2; head -c 262144 /dev/zero; echo first; exit 7".into(),
        ];
        assert_eq!(
            run_tests_with_limit(dir.path(), &cmd, 3, &[]),
            Some((false, "last".into()))
        );
    }
}
