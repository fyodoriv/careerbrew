//! Replay small squash-merged PRs in shared clones under the learn data root.

use crate::{append_jsonl, error, field, project, read_json, stamp, text, write_json, Result};
use regex::Regex;
use serde_json::{json, Value};
use std::ffi::OsStr;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;
use wait_timeout::ChildExt;

pub const SMALL_FILES: usize = 12;
pub const SMALL_LINES: usize = 500;
pub const TEST_TIMEOUT: Duration = Duration::from_secs(300);

fn git(repo: &Path, args: &[&str], check: bool) -> Result<String> {
    let out = Command::new("git")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .arg("-C")
        .arg(repo)
        .args(args)
        .output()?;
    if check && !out.status.success() {
        let shown = args.iter().take(2).copied().collect::<Vec<_>>().join(" ");
        let terms = careerbrew_setup::redaction::terms_from_env()
            .map_err(|message| error("ValueError", message))?;
        let stderr = String::from_utf8_lossy(&out.stderr);
        let message =
            careerbrew_policy::outputs::cut(careerbrew_policy::text::strip(&stderr), 200, &terms);
        return Err(error(
            "RuntimeError",
            format!(
                "git {shown} failed in {}: {message}",
                repo.file_name().unwrap_or_default().to_string_lossy()
            ),
        ));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

fn changes(repo: &Path, sha: &str) -> Result<Vec<(String, usize, String)>> {
    let stats = git(repo, &["show", "--numstat", "--format=", sha], true)?;
    let status = git(
        repo,
        &["show", "--name-status", "--format=", "--no-renames", sha],
        true,
    )?;
    let statuses = status
        .lines()
        .filter_map(|line| line.split_once('\t'))
        .collect::<std::collections::BTreeMap<_, _>>();
    let mut out = Vec::new();
    for line in stats.lines() {
        let mut parts = line.splitn(3, '\t');
        let add = parts.next().unwrap_or("0");
        let delete = parts.next().unwrap_or("0");
        let path = parts.next().unwrap_or("").to_owned();
        let changed = add.parse::<usize>().unwrap_or(0) + delete.parse::<usize>().unwrap_or(0);
        out.push((
            path.clone(),
            changed,
            statuses.get(path.as_str()).unwrap_or(&"M").to_string(),
        ));
    }
    Ok(out)
}

pub fn candidates(repo: &Path, limit: usize) -> Result<Vec<Value>> {
    let log = git(
        repo,
        &["log", "--first-parent", "--format=%H%x09%s", "HEAD"],
        true,
    )?;
    let pr_pattern = Regex::new(r"\(#(\d+)\)$").expect("PR regex");
    let test_pattern =
        Regex::new(r"(^|/)(tests?/.+\.py|test_[^/]+\.py|[^/]+_test\.py)$").expect("test regex");
    let mut out = Vec::new();
    for line in log.lines() {
        let (sha, subject) = line.split_once('\t').unwrap_or((line, ""));
        let Some(found) = pr_pattern.captures(subject) else {
            continue;
        };
        let files = changes(repo, sha)?;
        if files.len() > SMALL_FILES
            || files.iter().map(|(_, lines, _)| lines).sum::<usize>() > SMALL_LINES
        {
            continue;
        }
        let tests = files
            .iter()
            .filter(|(path, _, status)| {
                test_pattern.is_match(path) && status != "D" && !path.ends_with("conftest.py")
            })
            .map(|(path, _, _)| path.clone())
            .collect::<Vec<_>>();
        let sources = files
            .iter()
            .filter(|(path, _, _)| !tests.contains(path))
            .map(|(path, _, _)| path.clone())
            .collect::<Vec<_>>();
        let pr = found[1]
            .parse::<u64>()
            .map_err(|_| error("ValueError", "invalid replay PR number"))?;
        let title = pr_pattern.replace(subject, "").trim().to_owned();
        out.push(json!({"pr": pr, "sha": sha, "title": title, "tests": tests, "sources": sources, "files": files.len()}));
        if out.len() >= limit {
            break;
        }
    }
    Ok(out)
}

pub fn repo(root: &Path, project_name: &str, supplied: Option<&str>) -> Result<PathBuf> {
    if let Some(repo) = supplied {
        let path = match (repo.strip_prefix("~/"), std::env::var_os("HOME")) {
            (Some(rest), Some(home)) => PathBuf::from(home).join(rest),
            _ => PathBuf::from(repo),
        };
        return project::resolve(&path);
    }
    let manifest = project::manifest(root, project_name)?;
    let repo = manifest.get("sources").and_then(Value::as_array).into_iter().flatten().find(|source| text(field(source, "kind")) == "repo").ok_or_else(|| error("ValueError", format!("{project_name} has no staged repo: pass --repo PATH or run `careerbrew learn start {project_name} --repo PATH`")))?;
    Ok(PathBuf::from(text(field(repo, "path"))))
}

/// The replayed tests set up their own data folder: never hand them, or the
/// project's Python, the real one or its key.
fn hide_ours(process: &mut Command) {
    for (key, _) in std::env::vars_os() {
        if key.to_string_lossy().starts_with("CAREERBREW_") {
            process.env_remove(&key);
        }
    }
    process.env_remove("PYTHONHOME");
}

fn executable_python(path: PathBuf) -> Option<String> {
    let meta = path.metadata().ok()?;
    if !meta.is_file() || meta.permissions().mode() & 0o111 == 0 {
        return None;
    }
    // The replay runs in a clone. Keep the symlink name so a venv can
    // find its own pyvenv.cfg.
    std::path::absolute(path)
        .ok()?
        .into_os_string()
        .into_string()
        .ok()
}

// Probe outside the learned checkout. A broken interpreter must not hold up replay.
fn has_pytest(python: &str) -> bool {
    let mut probe = Command::new(python);
    hide_ours(&mut probe);
    let Ok(mut child) = probe
        // Grading replaces PYTHONPATH with the clone and allows user packages.
        .args(["-m", "pytest", "--version"])
        .env_remove("PYTHONPATH")
        .current_dir("/")
        .env("PYTEST_DISABLE_PLUGIN_AUTOLOAD", "1")
        .env_remove("PYTEST_ADDOPTS")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    else {
        return false;
    };
    if let Ok(Some(status)) = child.wait_timeout(Duration::from_secs(5)) {
        return status.success();
    }
    let _ = child.kill();
    let _ = child.wait();
    false
}

/// Select an explicit interpreter, the Careerbrew checkout's, or Python on PATH.
pub fn test_python(repo: &Path, supplied: Option<&str>) -> Result<String> {
    let learned = repo.join(".venv").canonicalize().ok();
    let outside_project = |path: PathBuf| {
        // A venv's python often links to a system interpreter. Check the
        // containing directory too, before following the final symlink.
        if let Some(venv) = &learned {
            if path.parent()?.canonicalize().ok()?.starts_with(venv)
                || path.canonicalize().ok()?.starts_with(venv)
            {
                return None;
            }
        }
        executable_python(path)
    };
    supplied
        .filter(|python| !python.is_empty())
        .map(str::to_owned)
        // This override is for synthetic fixtures and xtask.
        .or_else(|| {
            std::env::var("CAREERBREW_RUST12_PYTHON")
                .ok()
                .filter(|python| !python.is_empty())
        })
        .or_else(|| {
            outside_project(careerbrew_vault::checkout::root().join(".venv/bin/python"))
                .filter(|python| has_pytest(python))
        })
        .or_else(|| {
            std::env::split_paths(&std::env::var_os("PATH")?)
                .filter_map(|dir| outside_project(dir.join("python3"))).find(|python|has_pytest(python))
        })
        .ok_or_else(|| {
            error(
                "ValueError",
                "no Python to run the tests with: pass --python PATH (for example, --python /opt/tests/bin/python3)",
            )
        })
}

fn command(tests: &[String], python: &str) -> Vec<String> {
    vec![
        python.to_owned(),
        "-m".into(),
        "pytest".into(),
        "-q".into(),
        "-rA".into(),
        "--color=no".into(),
        "--no-header".into(),
        "-p".into(),
        "no:cacheprovider".into(),
        "-p".into(),
        "no:xdist".into(),
    ]
    .into_iter()
    .chain(tests.iter().cloned())
    .collect()
}

struct Outcome {
    missing_pytest: bool,
    code: Option<i32>,
    last: String,
    timed_out: bool,
    passed: Vec<String>,
}

fn cannot_run() -> careerbrew_projects::ProjectError {
    error(
        "ValueError",
        "The tests could not run. Check the interpreter, build and test dependencies.",
    )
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

/// Keep grading even when a test writes non-UTF-8 diagnostics.
fn decode(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes)
        .replace("\r\n", "\n")
        .replace('\r', "\n")
}

// Compare complete pytest node ids, including parameter names. Store only
// their digests in the task, never the test output.
fn passed_tests(folder: &Path, output: &str) -> Vec<String> {
    // Parameters can name files by absolute path. Replace the longer spelling
    // first when the canonical path contains the supplied path.
    let canonical = folder.canonicalize().ok();
    let mut roots = [Some(folder), canonical.as_deref()]
        .into_iter()
        .flatten()
        // A filesystem root would replace every separator in a relative ID.
        .filter(|path| path.file_name().is_some())
        .filter_map(Path::to_str)
        .collect::<Vec<_>>();
    roots.sort_unstable_by_key(|root| std::cmp::Reverse(root.len()));
    roots.dedup();
    output
        .lines()
        .filter_map(|line| {
            let node = line.strip_prefix("PASSED ")?;
            if !node.contains("::") {
                return None;
            }
            let stable = roots
                .iter()
                .fold(node.to_owned(), |id, root| id.replace(*root, "<checkout>"));
            Some(crate::digest(&stable))
        })
        .collect()
}

/// `now` is the `CAREERBREW_NOW` the caller was started with.
fn run(folder: &Path, command: &[String], now: Option<&OsStr>) -> Result<Outcome> {
    run_with_limit(folder, command, now, TEST_TIMEOUT)
}

fn run_with_limit(
    folder: &Path,
    command: &[String],
    now: Option<&OsStr>,
    limit: Duration,
) -> Result<Outcome> {
    let mut process = Command::new(command.first().ok_or_else(cannot_run)?);
    process
        .args(&command[1..])
        .current_dir(folder)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    hide_ours(&mut process);
    if let Some(now) = now {
        process.env("CAREERBREW_NOW", now);
    }
    process.env(
        "PYTHONPATH",
        format!(
            "{}{}{}",
            folder.join("src").display(),
            if cfg!(windows) { ";" } else { ":" },
            folder.display()
        ),
    );
    let mut child = process.spawn().map_err(|_| cannot_run())?;
    let deadline = std::time::Instant::now() + limit;
    let Some(done) = careerbrew_vault::capture::read_within(&mut child, deadline)? else {
        return Ok(Outcome {
            missing_pytest: false,
            code: None,
            timed_out: true,
            last: format!("timed out after {} s", limit.as_secs()),
            passed: Vec::new(),
        });
    };
    let (status, stdout, stderr) = (done.status, done.stdout, done.stderr);
    let stderr = decode(&stderr);
    // Match the interpreter's -m diagnostic, not an import in a traceback.
    let missing_pytest =
        status.code() == Some(1) && stderr.trim_end().ends_with(": No module named pytest");
    let combined = decode(&stdout) + &stderr;
    let terms = careerbrew_setup::redaction::terms_from_env()
        .map_err(|message| error("ValueError", message))?;
    let hidden = careerbrew_policy::outputs::redact(&combined, &terms);
    let last = last_line(&hidden);
    Ok(Outcome {
        missing_pytest,
        code: status.code(),
        last,
        timed_out: false,
        passed: passed_tests(folder, &combined),
    })
}

fn clone(repo: &Path, dest: &Path, parent: &str, sha: &str, tests: &[String]) -> Result<()> {
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let status = Command::new("git")
        .args(["clone", "-q", "--shared", "--no-checkout"])
        .arg(repo)
        .arg(dest)
        .status()?;
    if !status.success() {
        return Err(error("RuntimeError", "git clone failed"));
    }
    git(dest, &["checkout", "-q", "--detach", parent], true)?;
    let mut args = vec!["checkout", sha, "--"];
    args.extend(tests.iter().map(String::as_str));
    git(dest, &args, true)?;
    Ok(())
}

fn pick(repo: &Path, pr: u64) -> Result<Value> {
    for candidate in candidates(repo, 10_000)? {
        if candidate["pr"].as_u64() == Some(pr) {
            return Ok(candidate);
        }
    }
    Err(error(
        "KeyError",
        format!(
            "no small squash-merged PR #{pr} in {}; see `careerbrew learn replay list`",
            repo.file_name().unwrap_or_default().to_string_lossy()
        ),
    ))
}

enum Exercise {
    Ready(String),
    AlreadyPassed,
    Unusable(String),
}

/// Run the parent and the PR in separate clones. Only the parent's clone
/// can become a learner checkout. A collection error can be the exercise.
fn evaluate(
    repo: &Path,
    work: &Path,
    parent: &str,
    sha: &str,
    tests: &[String],
    cmd: &[String],
    progress: impl Fn(&str),
) -> Result<Exercise> {
    clone(repo, work, parent, sha, tests)?;
    let now = careerbrew_vault::clock::raw();
    progress("Running tests before the change.");
    let before = run(work, cmd, now.as_deref())?;
    if before.missing_pytest {
        return Err(error("ValueError", "pytest is missing in this Python. Pass --python PATH to an interpreter with pytest installed."));
    }
    if before.timed_out {
        return Ok(Exercise::Unusable(before.last));
    }
    if before.code == Some(0) {
        return Ok(Exercise::AlreadyPassed);
    }
    let scratch = tempfile::tempdir()?;
    let solution = scratch.path().join("solution");
    clone(repo, &solution, sha, sha, tests)?;
    progress("Running tests with the change.");
    let after = run(&solution, cmd, now.as_deref())?;
    if after.code != Some(0) {
        return Ok(Exercise::Unusable(format!(
            "the tests fail on the PR itself: {}",
            careerbrew_policy::outputs::cut(&after.last, 80, &[])
        )));
    }
    Ok(
        match after
            .passed
            .into_iter()
            .find(|id| !before.passed.contains(id))
        {
            Some(id) => Exercise::Ready(id),
            None => {
                Exercise::Unusable("No new passing test on the PR. Pick another exercise.".into())
            }
        },
    )
}

pub fn restart(root: &Path, project_name: &str, pr: u64) -> String {
    let folder = project::folder(root, project_name)
        .join("replay")
        .join(pr.to_string());
    format!(
        "To restart, move {} and {} aside, then run start again.",
        folder.display(),
        folder.with_extension("json").display()
    )
}

pub fn start(
    root: &Path,
    project_name: &str,
    pr: u64,
    supplied_repo: Option<&str>,
    python: Option<&str>,
) -> Result<Value> {
    let repo = repo(root, project_name, supplied_repo)?;
    let candidate = pick(&repo, pr)?;
    let tests = crate::strings(field(&candidate, "tests"));
    if tests.is_empty() {
        return Err(error("ValueError", format!("PR #{pr} changed no Python test file, so nothing can grade it; pick another (`careerbrew learn replay list`)")));
    }
    let sha = text(field(&candidate, "sha"));
    let parent = git(&repo, &["rev-parse", &format!("{sha}^")], true)?
        .trim()
        .to_owned();
    // Refuses before the clone, the first write.
    let python = test_python(&repo, python)?;
    let dest = project::folder(root, project_name)
        .join("replay")
        .join(pr.to_string());
    if dest.try_exists()? {
        let mut previous = read_json(
            root,
            &format!("learn/{}/replay/{pr}.json", project::slug(project_name)),
            Value::Null,
        )?;
        if !dest.join(".git").is_dir()
            || previous["sha"] != sha
            || !previous["failed_test"].is_string()
        {
            return Err(error("ValueError", restart(root, project_name, pr)));
        }
        previous["resumed"] = json!(true);
        return Ok(previous);
    }
    let relative = format!("learn/{}/replay/{pr}.json", project::slug(project_name));
    if root.join(&relative).try_exists()? {
        return Err(error("ValueError", restart(root, project_name, pr)));
    }
    let folder = dest.parent().expect("replay folder");
    std::fs::create_dir_all(folder)?;
    let scratch = tempfile::tempdir_in(folder)?;
    let work = scratch.path().join("clone");
    let cmd = command(&tests, &python);
    let failed = match evaluate(&repo, &work, &parent, &sha, &tests, &cmd, |stage| {
        eprintln!("{stage}")
    })? {
        Exercise::Ready(id) => id,
        Exercise::AlreadyPassed => {
            return Err(error(
                "ValueError",
                "The tests already pass before the PR. Pick another exercise.",
            ))
        }
        Exercise::Unusable(reason) => return Err(error("ValueError", reason)),
    };
    std::fs::rename(work, &dest)?;
    let task = json!({"pr": pr, "title": text(field(&candidate, "title")), "sha": sha, "parent": parent, "tests": tests, "dir": dest, "cmd": cmd, "failed_test": failed, "started": stamp()});
    write_json(root, &relative, &task)?;
    Ok(task)
}

pub fn check(root: &Path, project_name: &str, pr: u64) -> Result<Value> {
    let now = careerbrew_vault::clock::raw();
    check_at(root, project_name, pr, now.as_deref())
}

/// `check` for a caller that has pinned its own clock: the tests get `now`.
pub fn check_at(root: &Path, project_name: &str, pr: u64, now: Option<&OsStr>) -> Result<Value> {
    let relative = format!("learn/{}/replay/{pr}.json", project::slug(project_name));
    let task = read_json(root, &relative, Value::Null)?;
    if task.is_null() {
        return Err(error("KeyError", format!("no replay task #{pr} in {project_name}; start it with `careerbrew learn replay start {project_name} {pr}`")));
    }
    let command = crate::strings(field(&task, "cmd"));
    let failed = task["failed_test"].as_str().ok_or_else(|| {
        error(
            "ValueError",
            format!(
                "No failing test was recorded at start. {}",
                restart(root, project_name, pr)
            ),
        )
    })?;
    let outcome = run(Path::new(&text(field(&task, "dir"))), &command, now)?;
    let passed = outcome.code == Some(0) && outcome.passed.iter().any(|node| node == failed);
    let last = if outcome.code == Some(0) && !passed {
        "The test that failed at start did not pass.".to_owned()
    } else {
        outcome.last
    };
    let row = json!({"pr": pr, "passed": passed, "at": stamp()});
    append_jsonl(
        root,
        &format!("learn/{}/replay.jsonl", project::slug(project_name)),
        std::slice::from_ref(&row),
    )?;
    let mut answer = row.as_object().expect("replay row").clone();
    answer.insert("last".into(), json!(last));
    answer.insert(
        "tests".into(),
        field(&task, "tests").cloned().unwrap_or_else(|| json!([])),
    );
    Ok(Value::Object(answer))
}

pub fn runnable(repo: &Path, candidate: &Value, python: Option<&str>) -> Result<(bool, String)> {
    let tests = crate::strings(field(candidate, "tests"));
    if tests.is_empty() {
        return Ok((false, "no Python test file".into()));
    }
    if !crate::strings(field(candidate, "sources"))
        .iter()
        .any(|source| !source.ends_with(".md"))
    {
        return Ok((false, "only docs changed besides the tests".into()));
    }
    let sha = text(field(candidate, "sha"));
    let parent = git(repo, &["rev-parse", &format!("{sha}^")], true)?
        .trim()
        .to_owned();
    let python = test_python(repo, python)?;
    let temp = tempfile::Builder::new()
        .prefix("careerbrew-replay-")
        .tempdir()?;
    let dest = temp.path().join("clone");
    let cmd = command(&tests, &python);
    Ok(
        match evaluate(repo, &dest, &parent, &sha, &tests, &cmd, |_| {})? {
            Exercise::Ready(_) => (true, "fails before, passes after".into()),
            Exercise::AlreadyPassed => (false, "the tests already pass before the PR".into()),
            Exercise::Unusable(reason) => (false, reason),
        },
    )
}

pub fn measure(repo: &Path, limit: usize, python: Option<&str>) -> Result<Value> {
    let mut rows = Vec::new();
    for candidate in candidates(repo, limit)? {
        let (runnable, why) = runnable(repo, &candidate, python)?;
        rows.push(json!({"pr": candidate["pr"], "runnable": runnable, "why": why}));
    }
    let runnable = rows.iter().filter(|row| row["runnable"] == true).count();
    let share = if rows.is_empty() {
        Value::Null
    } else {
        json!(careerbrew_projects::python_round(
            runnable as f64 / rows.len() as f64,
            3
        ))
    };
    Ok(json!({"prs": rows.len(), "runnable": runnable, "share": share, "rows": rows}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_deadline_covers_each_inherited_pipe_and_the_child() {
        let dir = tempfile::tempdir().unwrap();
        for script in [
            "echo partial; sleep 4 2>/dev/null & exit 0",
            "echo partial >&2; sleep 4 >/dev/null & exit 0",
            "exec sleep 4 >/dev/null 2>&1",
        ] {
            let cmd = ["/bin/sh".into(), "-c".into(), script.into()];
            let start = std::time::Instant::now();
            let got = run_with_limit(dir.path(), &cmd, None, Duration::from_secs(1)).unwrap();
            assert!(got.timed_out, "{script}");
            assert_eq!(got.last, "timed out after 1 s");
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
        let result = run_with_limit(dir.path(), &cmd, None, Duration::from_secs(3)).unwrap();
        assert_eq!(result.code, Some(7));
        assert_eq!(result.last, "last");
    }

    #[cfg(unix)]
    #[test]
    fn checkout_aliases_match_but_parameter_files_stay_distinct() {
        let dir = tempfile::tempdir().unwrap();
        let real = dir.path().canonicalize().unwrap();
        let alias = real.join("alias");
        std::os::unix::fs::symlink(&real, &alias).unwrap();
        let ids = |root: &Path, file: &str| {
            passed_tests(
                &alias,
                &format!("PASSED test.py::test_path[{}/{file}]", root.display()),
            )
        };
        assert_eq!(ids(&alias, "a.txt"), ids(&real, "a.txt"));
        assert_ne!(ids(&alias, "a.txt"), ids(&real, "b.txt"));
    }

    #[test]
    fn filesystem_root_preserves_relative_test_ids() {
        let node = "tests/test_add.py::test_add";
        assert_eq!(
            passed_tests(Path::new("/"), &format!("PASSED {node}")),
            vec![crate::digest(node)]
        );
    }

    #[test]
    fn timeout_is_a_failed_result_not_a_spawn_error() {
        let cmd = ["/bin/sh".into(), "-c".into(), "exec /bin/sleep 2".into()];
        let result = run_with_limit(Path::new("."), &cmd, None, Duration::ZERO).unwrap();
        assert_ne!(result.code, Some(0));
        assert_eq!(result.last, "timed out after 0 s");
    }

    #[test]
    fn replay_takes_the_supplied_python() {
        let supplied = test_python(Path::new("."), Some("/mine/python"));
        assert_eq!(supplied.unwrap(), "/mine/python");
    }
}
