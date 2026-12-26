//! Seed the synthetic data roots of the browser suites (#2246).
//!
//! `web-seed <fixtures folder>`; `tests/e2e/web-seed-and-serve.sh` sets the
//! environment, runs this, then serves. Each step is one `careerbrew` command,
//! run by the release program. Python runs a step only when the program hands
//! it over (exit 64), when there is no release build (not on CI: the seed
//! stops there), or with `CAREERBREW_NATIVE=off`.
//! The command census supplies its own Cargo-built binary with
//! `CAREERBREW_WEB_SEED_TEST_BIN` and requires every step to finish natively.

use careerbrew_vault::store::Store;
use careerbrew_vault::synthetic::key_for_data;
use chrono::{Datelike, Days, NaiveDate, NaiveDateTime, TimeDelta, Weekday};
use serde_json::{json, Value};
use std::ffi::OsString;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};

/// The day `tests/fixtures/feed/web-asks.jsonl` is dated around.
const FIXTURE_DAY: (i32, u32, u32) = (2026, 10, 19);
const TIME: &str = "%Y-%m-%dT%H:%M:%S";

// Process lifetime only: the signal handler stores one flag.
static STOP: AtomicBool = AtomicBool::new(false);
extern "C" fn stop(_: libc::c_int) {
    STOP.store(true, Ordering::Relaxed);
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (next, fix) = match args.as_slice() {
        [fix] => (false, Path::new(fix)),
        [flag, fix] if flag == "--next-step" => (true, Path::new(fix)),
        _ => {
            eprintln!("usage: web-seed [--next-step] <fixtures folder>");
            return ExitCode::from(2);
        }
    };
    // The Next step case makes its own home. A home it is given must be a test home all the same.
    let named = std::env::var_os("CAREERBREW_HOME").is_some_and(|v| !v.is_empty());
    let home = test_home();
    if home.is_none() && (!next || named) {
        eprintln!("web seed requires a test home");
        return ExitCode::from(2);
    }
    let done = match home {
        Some(home) if !next => seed(&home, fix),
        _ => next_step(fix),
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(fault) => {
            eprintln!("web seed: {fault}");
            ExitCode::FAILURE
        }
    }
}

/// The made-up home of the Next step case (`web/e2e/feed.spec.ts`): the end of
/// work at 17:30, one open ask and no task. The native front beside this program
/// serves it with no Python until a signal.
fn next_step(fix: &Path) -> Result<(), String> {
    let fail = |e: std::io::Error| e.to_string();
    let day = std::env::var("CAREERBREW_NEXT_STEP_DAY")
        .map_err(|_| "CAREERBREW_NEXT_STEP_DAY is not set")?;
    for signal in [libc::SIGINT, libc::SIGTERM, libc::SIGHUP] {
        // SAFETY: a process-lifetime handler that only stores a flag, set before any child starts.
        if unsafe { libc::signal(signal, stop as *const () as libc::sighandler_t) } == libc::SIG_ERR
        {
            return Err(fail(std::io::Error::last_os_error()));
        }
    }
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let scratch = tempfile::Builder::new()
        .prefix("careerbrew-next-step-")
        .tempdir()
        .map_err(fail)?;
    let root = scratch.path();
    let home = root.join("home");
    std::fs::create_dir(&home).map_err(fail)?;
    for (name, path) in [
        ("HOME", home.clone()),
        ("XDG_CONFIG_HOME", home.join("config")),
        ("XDG_CACHE_HOME", home.join("cache")),
        ("XDG_STATE_HOME", home.join("state")),
        ("CAREERBREW_HOME", root.join("data")),
        ("CAREERBREW_KEY_FILE", root.join("key")),
        ("CAREERBREW_PAIR_KEY_FILE", root.join("pair")),
        ("CAREERBREW_BACKUP_DIRS", root.join("backups")),
        ("CAREERBREW_COMMANDS_DIR", root.join("commands")),
        ("CAREERBREW_PUBLIC_CARDS", root.join("cards")),
        ("CAREERBREW_CLAUDE_CONFIG", home.join("claude.json")),
        ("CAREERBREW_CODEX_CONFIG", home.join("codex.toml")),
        ("CAREERBREW_NATIVE_REPO", repo.clone()),
    ] {
        std::env::set_var(name, path);
    }
    for (name, value) in [
        ("CAREERBREW_NOW", format!("{day}T17:16:00")),
        ("CAREERBREW_EVENTS", "off".into()),
        ("CAREERBREW_LLM", "off".into()),
        ("CAREERBREW_NOTIFY", "off".into()),
        ("CAREERBREW_POSTHOG_KEY", String::new()),
        ("CAREERBREW_TELEMETRY_URL", "http://127.0.0.1:9".into()),
    ] {
        std::env::set_var(name, value);
    }
    let program = |name: &str| std::env::current_exe().map(|seed| seed.with_file_name(name));
    let native = program("careerbrew-native").map_err(fail)?;
    let row = std::fs::read_to_string(fix.join("feed/next-step-ask.jsonl")).map_err(fail)?;
    let mut row: Value = serde_json::from_str(row.trim()).map_err(|e| e.to_string())?;
    row["at"] = json!(format!("{day}T16:00:00"));
    for (argv, stdin) in [
        (&["config", "set", "work_end", "17:30"][..], String::new()),
        (&["work", "feed", "add", "-"][..], format!("{row}\n")),
    ] {
        let (code, errors) = call(&native, argv, &stdin, &[])?;
        if code != Some(0) {
            return Err(format!("`careerbrew {}` failed\n{errors}", argv.join(" ")));
        }
    }
    let mut front = Command::new(program("web-component").map_err(fail)?)
        .args(["serve", "--port", "0", "--dist"])
        .arg(repo.join("web/dist"))
        .env("CAREERBREW_SERVE_TOKEN", "e2e-token-not-secret")
        .stdout(Stdio::piped())
        .spawn()
        .map_err(fail)?;
    let served = announce(&mut front);
    let _ = front.kill();
    let _ = front.wait();
    served
}

/// Print the address of `front` in the words Playwright waits for, and stay until a signal.
fn announce(front: &mut std::process::Child) -> Result<(), String> {
    let mut lines = BufReader::new(front.stdout.take().ok_or("no front output")?);
    let mut line = String::new();
    lines.read_line(&mut line).map_err(|e| e.to_string())?;
    let address = line
        .strip_prefix("careerbrew web app (native): ")
        .and_then(|rest| rest.split_whitespace().next())
        .ok_or("the native front did not announce its port")?;
    println!("careerbrew next-step fixture: {address}");
    while !STOP.load(Ordering::Relaxed) {
        if front.try_wait().map_err(|e| e.to_string())?.is_some() {
            return Err("the native front stopped".into());
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    Ok(())
}

/// Python's `cli._test_owner` check of the marker: only a fixture can opt a
/// home into piped owner input.
fn test_home() -> Option<PathBuf> {
    let root = PathBuf::from(std::env::var_os("CAREERBREW_HOME").filter(|v| !v.is_empty())?);
    let name = root.file_name()?.to_str()?;
    if root.symlink_metadata().is_ok_and(|m| m.is_symlink()) {
        return None;
    }
    let marker = root
        .with_file_name(format!(".{name}.careerbrew-test-owner"))
        .symlink_metadata()
        .ok()?;
    (marker.is_file() && marker.len() == 0).then_some(root)
}

struct Seed {
    repo: PathBuf,
    /// This explicit test binary serves every step or the seed fails.
    test_native: Option<PathBuf>,
    /// `CAREERBREW_NATIVE=off`: every step runs on Python.
    python_only: bool,
    /// `CI=true`: a missing release build stops the seed.
    on_ci: bool,
}

impl Seed {
    /// The two switches, read through `env`. A release program that is not the build of the sources in `repo`
    /// stops the seed: without this, a machine seeds with whatever it built last.
    fn new(repo: PathBuf, env: impl Fn(&str) -> Option<OsString>) -> Result<Seed, String> {
        let is = |name: &str, value: &str| env(name).is_some_and(|set| set == value);
        let test_native = env("CAREERBREW_WEB_SEED_TEST_BIN").map(PathBuf::from);
        let python_only = is("CAREERBREW_NATIVE", "off");
        let native = repo.join("target/release/careerbrew-native");
        if test_native.is_none() && !python_only && native.is_file() {
            let check = Command::new("bash")
                .args(["scripts/build-native.sh", "--check"])
                .current_dir(&repo)
                .env_remove("CAREERBREW_NATIVE_BIN")
                .status()
                .map_err(|e| format!("scripts/build-native.sh --check did not run: {e}"))?;
            if !check.success() {
                return Err(format!(
                    "{} is not the build of the current sources: run scripts/build-native.sh, then start the seed again",
                    native.display()
                ));
            }
        }
        Ok(Seed {
            on_ci: is("CI", "true"),
            repo,
            test_native,
            python_only,
        })
    }

    fn cb(&self, argv: &[&str]) -> Result<(), String> {
        self.run(argv, "", &[])
    }

    /// One command: its output is dropped, and a failure stops the seed.
    fn run(&self, argv: &[&str], stdin: &str, env: &[(&str, &str)]) -> Result<(), String> {
        let (code, errors) = if let Some(native) = &self.test_native {
            call(native, argv, stdin, env)?
        } else {
            self.run_browser(argv, stdin, env)?
        };
        if code != Some(0) {
            return Err(format!(
                "`careerbrew {}` exited {}\n{errors}",
                argv.join(" "),
                code.map_or_else(|| "on a signal".into(), |c| c.to_string()),
            ));
        }
        Ok(())
    }

    fn run_browser(
        &self,
        argv: &[&str],
        stdin: &str,
        env: &[(&str, &str)],
    ) -> Result<(Option<i32>, String), String> {
        let native = self.repo.join("target/release/careerbrew-native");
        if !self.python_only && self.on_ci && !native.is_file() {
            return Err(format!(
                "no release program at {}: on CI the seed does not run on Python instead (scripts/build-native.sh)",
                native.display()
            ));
        }
        let mut done = None;
        if !self.python_only && native.is_file() {
            let out = call(&native, argv, stdin, env)?;
            if out.0 == Some(64) {
                note_handover(argv, &out.1);
            } else {
                done = Some(out);
            }
        }
        match done {
            Some(out) => Ok(out),
            None => {
                note_python(argv);
                call(&self.repo.join(".venv/bin/careerbrew"), argv, stdin, env)
            }
        }
    }
}

/// The exit code and standard error of one program.
fn call(
    program: &Path,
    argv: &[&str],
    stdin: &str,
    env: &[(&str, &str)],
) -> Result<(Option<i32>, String), String> {
    let mut command = Command::new(program);
    command
        .args(argv)
        .envs(env.iter().copied())
        .env("CAREERBREW_TEST_OWNER", "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    let mut child = command
        .spawn()
        .map_err(|e| format!("cannot start {}: {e}", program.display()))?;
    if let Some(mut pipe) = child.stdin.take() {
        // A command that reads nothing may close its end first.
        let _ = pipe.write_all(stdin.as_bytes());
    }
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    Ok((
        out.status.code(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    ))
}

/// The log that `var` names, only when it is a file in the story runner's own folder:
/// `$E2E_LOGS` with the mark that `scripts/e2e.sh` writes (as `tests/e2e/lib.sh`).
fn runner_log(env: impl Fn(&str) -> Option<OsString>, var: &str) -> Option<PathBuf> {
    let folder = PathBuf::from(env("E2E_LOGS").filter(|v| !v.is_empty())?);
    let path = PathBuf::from(env(var)?);
    let marked = folder
        .join(".e2e-runner")
        .symlink_metadata()
        .is_ok_and(|m| m.is_file());
    let link = path.symlink_metadata().is_ok_and(|m| m.is_symlink());
    (marked && !link && path.parent() == Some(folder.as_path())).then_some(path)
}

/// Counted with the other Python starts of the stories (`scripts/e2e.sh`).
fn note_python(argv: &[&str]) {
    let Some(path) = runner_log(|name| std::env::var_os(name), "E2E_PYTHON_STARTS") else {
        return;
    };
    let words = argv.iter().take(2).copied().collect::<Vec<_>>().join(" ");
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .append(true)
        .create(true)
        .open(path)
    {
        let _ = writeln!(file, "web-seed\t{words}");
    }
}

/// The same hand-over line as `handed_over` of `tests/e2e/lib.sh`: `scripts/e2e.sh` checks it.
fn note_handover(argv: &[&str], errors: &str) {
    let Some(path) = runner_log(|name| std::env::var_os(name), "E2E_HANDOVERS") else {
        return;
    };
    let plain = |w: &str| {
        w.starts_with(|c: char| c.is_ascii_lowercase())
            && w.chars().all(|c| c.is_ascii_lowercase() || c == '-')
    };
    let words: Vec<&str> = argv
        .iter()
        .filter_map(|word| match word.strip_prefix("--") {
            Some(flag) => {
                let name = flag.split('=').next().unwrap_or(flag);
                plain(name).then(|| &word[..name.len() + 2])
            }
            None => plain(word).then_some(*word),
        })
        .collect();
    let why = if errors.contains("refused: possible causes") {
        "possible causes"
    } else {
        errors
            .lines()
            .find_map(|line| line.strip_prefix("refused: - "))
            .unwrap_or("no sentence")
    };
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .append(true)
        .create(true)
        .open(path)
    {
        let _ = writeln!(file, "web-seed {}\t{why}", words.join(" "));
    }
}

/// Each event of the work feed fixture moves from its Monday to the pinned day
/// and keeps its local time and its distance in workdays (Monday to Friday).
/// So at the pinned 09:00 every ask waits the same work time on any day.
fn moved_asks(text: &str, day: NaiveDate) -> Result<String, String> {
    let (year, month, date) = FIXTURE_DAY;
    let fixture_day = NaiveDate::from_ymd_opt(year, month, date).ok_or("bad fixture day")?;
    let workday = |d: NaiveDate| !matches!(d.weekday(), Weekday::Sat | Weekday::Sun);
    let mut out = String::new();
    for line in text.lines() {
        let event: Value = serde_json::from_str(line).map_err(|e| e.to_string())?;
        let old = event["at"].as_str().ok_or("an event has no `at`")?;
        // The local wall time: the server adds its time zone.
        let wall = old.get(..19).unwrap_or(old);
        let at = NaiveDateTime::parse_from_str(wall, TIME).map_err(|e| format!("{old}: {e}"))?;
        let span = (fixture_day - at.date()).num_days().max(0);
        let mut back = (0..span)
            .filter(|k| workday(at.date() + TimeDelta::days(*k)))
            .count();
        let mut moved = day;
        while back > 0 {
            moved = moved - Days::new(1);
            back -= usize::from(workday(moved));
        }
        let new = moved.and_time(at.time()).format(TIME).to_string();
        out.push_str(&line.replacen(old, &new, 1));
        out.push('\n');
    }
    Ok(out)
}

/// `review` saves a report. For the pictures (`CAREERBREW_VISUAL_SEED=1`, set
/// by the visual config only) the watcher's measure is pinned first.
fn review_step(
    home: &Path,
    env: impl Fn(&str) -> Option<OsString>,
    review: impl FnOnce() -> Result<(), String>,
) -> Result<(), String> {
    if env("CAREERBREW_VISUAL_SEED").is_some_and(|value| value == "1") {
        let key_file = env("CAREERBREW_KEY_FILE").ok_or("CAREERBREW_KEY_FILE is not set")?;
        pin_watcher_cpu(home, Path::new(&key_file))?;
    }
    review()
}

/// Pin the watcher's measure before the saved Reports data reads it, and keep
/// the other fields of its state.
fn pin_watcher_cpu(home: &Path, key_file: &Path) -> Result<(), String> {
    let key = |create| key_for_data(home, key_file, create);
    let store = Store::new(home, true, &key);
    let path = home.join("day/watch.json");
    let text = store
        .read_text(&path, Some(r#"{"state": "off"}"#), false)
        .map_err(|_| "cannot read the watcher state")?
        .unwrap_or_default();
    let mut state: Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    state
        .as_object_mut()
        .ok_or("the watcher state is no object")?
        .insert("cpu_history".into(), json!([120]));
    store
        .write_text(&path, &state.to_string())
        .map_err(|_| "cannot write the watcher state".into())
}

const SEED_REPORTS: [(u32, &str, &str, &str); 4] = [
    (1, "Northwind", "Staff Software Engineer, Platform", "4.8"),
    (2, "Northwind", "Senior Frontend Engineer", "3.9"),
    (3, "Contoso", "Senior Backend Engineer", "4.1"),
    (4, "Fabrikam", "Senior Software Engineer, AI", "3.7"),
];

/// The career-ops evaluation reports (docs/career-ops.md): the strategy and the
/// Command center rank them by score. A home with reports already is a used one.
fn seed_reports(home: &Path) -> Result<(), String> {
    let fail = |e: std::io::Error| e.to_string();
    let reports = home.join("career-ops/reports");
    std::fs::create_dir_all(home.join("career-ops")).map_err(fail)?;
    std::fs::create_dir(&reports).map_err(|e| format!("{}: {e}", reports.display()))?;
    for (num, company, role, score) in SEED_REPORTS {
        let slug = company.to_lowercase();
        let text = format!("# Evaluation: {company} — {role}\n\n**URL:** https://jobs.example.com/{slug}/{num}\n**Score:** {score}/5\n**Decision:** Apply\n");
        std::fs::write(reports.join(format!("{num:03}-{slug}.md")), text).map_err(fail)?;
    }
    Ok(())
}

#[allow(clippy::too_many_lines)] // one list of seed steps, read top to bottom
fn seed(home: &Path, fix: &Path) -> Result<(), String> {
    let s = Seed::new(Path::new(env!("CARGO_MANIFEST_DIR")).join(".."), |name| {
        std::env::var_os(name)
    })?;
    let fail = |e: std::io::Error| e.to_string();
    let fix_text = fix.display().to_string();
    let now = std::env::var("CAREERBREW_NOW").map_err(|_| "CAREERBREW_NOW is not set")?;
    let day: NaiveDate = now
        .get(..10)
        .and_then(|d| d.parse().ok())
        .ok_or("CAREERBREW_NOW does not start with a day")?;
    s.cb(&["init"])?;
    seed_reports(home)?;
    std::fs::write(
        home.join("day/calendars.yaml"),
        format!("calendars: [{{kind: ics, path: '{fix_text}/calendar/work.ics'}}]\n"),
    )
    .map_err(fail)?;
    s.cb(&["jobs", "strategy"])?;
    s.cb(&[
        "work",
        "task",
        "Write the queue design doc",
        "--impact",
        "3",
        "--hours",
        "1.5",
        "--competencies",
        "design",
    ])?;
    // Task pm-why-it-matters: its expected impact gives the PM update's line an owner-only "why it matters" note.
    s.cb(&[
        "work",
        "impact",
        "t001",
        "--expect",
        "fewer queue questions in design review",
        "--who",
        "the platform team",
    ])?;
    // Issue #143: a task with its own why (a URL in it) and links: a file, a labeled ticket, a channel to post
    // in, and a javascript: value that must stay text. It is the top task, so Dashboard, Today, and Week show it.
    s.cb(&[
        "work",
        "task",
        "Fix the flaky checkout test",
        "--impact",
        "3",
        "--hours",
        "0.5",
        "--why",
        "CI failed twice: https://ci.example.com/builds/812",
        "--link",
        "https://code.example.com/acme/shop/src/branch/main/tests/test_checkout.py",
        "--link",
        "ticket=https://jira.example.com/browse/SHOP-12",
        "--link",
        "post in #checkout=https://slack.example.com/archives/C0CHECKOUT",
        "--link",
        "javascript:alert(1)",
    ])?;
    s.cb(&[
        "work",
        "task",
        "Migrate billing jobs",
        "--impact",
        "5",
        "--hours",
        "6",
        "--due",
        "2026-10-21",
    ])?;
    s.cb(&[
        "work",
        "task",
        "Plan the Q1 platform roadmap",
        "--impact",
        "4",
        "--hours",
        "12",
        "--due",
        "2026-11-12",
        "--competencies",
        "impact",
    ])?;
    // A team goal list with parents and links (issue #69).
    s.cb(&[
        "work",
        "project",
        "import",
        &format!("{fix_text}/projects/team-goals.csv"),
    ])?;
    // The latest change in Watch list (issue #172).
    s.cb(&[
        "work",
        "project",
        "update",
        "billing",
        "team",
        "Sam Lee is the new tech lead",
    ])?;
    s.cb(&[
        "work",
        "note",
        "feat: shipped order export",
        "--tags",
        "delivery",
        "--impact",
        "used by 40% of merchants",
    ])?;
    s.cb(&[
        "work",
        "note",
        "Led the checkout incident review",
        "--tags",
        "ownership",
    ])?;
    s.cb(&[
        "prep",
        "story",
        "Raised the bar on testing",
        "--competencies",
        "quality,leadership",
    ])?;
    s.cb(&["prep", "check", "Stripe", "--yes", "logistics,environment"])?;
    s.cb(&[
        "import",
        "notion",
        "--dir",
        &format!("{fix_text}/notion-bundle"),
    ])?;
    s.cb(&["day", "watch", "once"])?;
    // Standup rows (issue #110), as a plugin passes them: yours, Sam's (a note of yours matches "checkout"),
    // and Ana's (nothing matches).
    let rows = r#"[{"title": "Order export", "status": "In review", "owner": "me", "aliases": ["order export"]}, {"title": "Checkout reliability", "status": "In progress", "owner": "Sam Lee", "aliases": ["checkout"]}, {"title": "Search ranking", "status": "To do", "owner": "Ana"}, {"title": "Rollout plan", "status": "In progress", "owner": "me"}]"#;
    s.run(&["work", "standup", "--rows", "-"], rows, &[])?;
    // Issue #229: an agent's talking point and a Slack thread careerbrew does not collect, both on "Rollout plan",
    // which has no other work. The thread is an hour before the pinned clock, so it is inside the window on any day.
    let clock = now.get(..16).unwrap_or(&now);
    let hour_ago = (NaiveDateTime::parse_from_str(clock, "%Y-%m-%dT%H:%M")
        .map_err(|e| format!("{now}: {e}"))?
        - TimeDelta::hours(1))
    .format("%Y-%m-%dT%H:%M")
    .to_string();
    let extra = home.join("tmp-standup-extra.json");
    let thread = json!([{"title": "Agreed the rollout order with support", "at": hour_ago, "kind": "slack",
        "url": "https://slack.example.com/archives/C0ROLLOUT/p1", "row": "Rollout plan"}]);
    std::fs::write(&extra, thread.to_string()).map_err(fail)?;
    let talk = json!({"Rollout plan": "Agreed the rollout order with support in Slack. Next: the first region goes live on Wednesday. Nothing blocks it."});
    s.run(
        &[
            "work",
            "standup",
            "--talk",
            "-",
            "--extra",
            &extra.display().to_string(),
        ],
        &talk.to_string(),
        &[],
    )?;
    std::fs::remove_file(&extra).map_err(fail)?;
    // Notifications (issue #74): opted in, a page and a DM in the feed, and an agent's task suggestion.
    // CAREERBREW_NOTIFY=off keeps them in the web app only: no pop-up during a test run.
    // Both are dated on the pinned day: an event older than 24 h is not news. Local time (no Z), like the work
    // feed fixture below: in UTC a winter day would sort them before its 08:15 DM.
    // The day before has a log too, so Today's "Earlier day" picker has a day to open.
    let before = format!("{}T17:00", day - Days::new(1));
    s.run(&["day", "log"], "", &[("CAREERBREW_NOW", &before)])?;
    s.cb(&["config", "set", "notify_events", "true"])?;
    s.cb(&["config", "set", "notify_min_priority", "3"])?;
    let feed = format!(
        concat!(
            r#"{{"id": "pagerduty:PSEED1", "source": "pagerduty", "kind": "page", "status": "triggered", "at": "{day}T08:40:00", "title": "Page: checkout latency over SLO", "actor": "other", "to_me": true, "thread": "pagerduty:PSEED1", "url": "https://pagerduty.example.com/incidents/PSEED1"}}"#,
            "\n",
            r#"{{"id": "slack:D1:1760877000.000100", "source": "slack", "kind": "dm", "at": "{day}T08:30:00", "title": "DM from Sam: can you look at the rollout?", "actor": "other", "to_me": true, "thread": "slack:D1", "url": "https://slack.example.com/archives/D1/p1760877000000100"}}"#,
            "\n",
        ),
        day = day
    );
    s.run(&["work", "feed", "add", "-"], &feed, &[])?;
    s.cb(&[
        "work",
        "task",
        "Review the rollout checklist",
        "--source",
        "agent",
        "--why",
        "the release is Thursday",
    ])?;
    s.cb(&["notify", "check"])?;
    // Work feed (US-63): 2 more open asks, 1 answered, 1 personal, 1 fyi. Added after the check, so they stay out
    // of the notifications above; Today lists 4 open asks (these 2, then the page and the DM).
    let asks = std::fs::read_to_string(fix.join("feed/web-asks.jsonl")).map_err(fail)?;
    s.run(&["work", "feed", "add", "-"], &moved_asks(&asks, day)?, &[])?;
    s.cb(&["day", "plan"])?; // run pages for the Reports view; review's is the newest
    review_step(home, |name| std::env::var_os(name), || s.cb(&["review"]))?;
    // A synthetic local speech-to-text.
    s.cb(&[
        "config",
        "set",
        "stt_command",
        &format!("{fix_text}/voice/fake-stt.sh {{audio}}"),
    ])?;
    // Slack is connected with a synthetic token, and the server reads recorded answers instead of the network, so
    // Today's "Send to Slack" really sends (tests/fixtures/http/slack.com). Set last, after every seed step.
    // The shell wrapper exports the same two values for the server.
    let http = std::env::var("CAREERBREW_HTTP_FIXTURES")
        .unwrap_or_else(|_| fix.join("http").display().to_string());
    s.run(
        &["connect", "slack", "--ref", "env:CB_SLACK", "--no-verify"],
        "",
        &[
            ("CB_SLACK", "synthetic-not-a-token"),
            ("CAREERBREW_HTTP_FIXTURES", &http),
        ],
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moving_asks_preserves_elapsed_workdays_and_local_time() {
        let asks = "{\"id\": \"a\", \"at\": \"2026-10-15T16:30:00\"}\n{\"id\": \"b\", \"at\": \"2026-10-19T08:15:00\"}\n";
        let day = NaiveDate::from_ymd_opt(2026, 10, 21).unwrap();
        assert_eq!(
            moved_asks(asks, day).unwrap(),
            "{\"id\": \"a\", \"at\": \"2026-10-19T16:30:00\"}\n{\"id\": \"b\", \"at\": \"2026-10-21T08:15:00\"}\n"
        );
    }

    #[test]
    fn only_the_visual_seed_pins_the_measure_and_it_does_so_before_review() {
        for (visual, expected) in [(Some("1"), 120), (Some("0"), 780), (None, 780)] {
            let folder = tempfile::tempdir().unwrap();
            let home = folder.path().join("data");
            let key_file = folder.path().join("key");
            let key = |create| key_for_data(&home, &key_file, create);
            let store = Store::new(&home, true, &key);
            std::fs::create_dir_all(home.join("day")).unwrap();
            let path = home.join("day/watch.json");
            store
                .write_text(&path, r#"{"cpu_history": [780]}"#)
                .unwrap();
            let mut seen = None;
            // Answers for the two exact names only: another name reads as unset.
            let env = |name: &str| match name {
                "CAREERBREW_VISUAL_SEED" => visual.map(OsString::from),
                "CAREERBREW_KEY_FILE" => Some(key_file.clone().into_os_string()),
                _ => None,
            };
            review_step(&home, env, || {
                seen = store.read_text(&path, None, false).unwrap();
                Ok(())
            })
            .unwrap();
            let state: Value = serde_json::from_str(&seen.unwrap()).unwrap();
            assert_eq!(state["cpu_history"], json!([expected]), "{visual:?}");
        }
    }

    #[test]
    fn the_seed_reads_its_two_switches_by_their_names() {
        // Answers for one exact name only: another name reads as unset.
        let seed = |name: &'static str, value: &'static str| {
            let env = move |asked: &str| (asked == name).then(|| OsString::from(value));
            let seed = Seed::new(PathBuf::from("no-such-repo"), env).unwrap();
            (seed.python_only, seed.on_ci)
        };
        assert_eq!(seed("CAREERBREW_NATIVE", "off"), (true, false));
        assert_eq!(seed("CI", "true"), (false, true));
        assert_eq!(seed("CAREERBREW_NATIVE", "on"), (false, false));
        assert_eq!(seed("CI", "false"), (false, false));
    }

    #[test]
    fn a_release_build_of_other_sources_stops_the_seed() {
        let folder = tempfile::tempdir().unwrap();
        let repo = folder.path();
        std::fs::create_dir_all(repo.join("scripts")).unwrap();
        std::fs::create_dir_all(repo.join("target/release")).unwrap();
        std::fs::write(repo.join("target/release/careerbrew-native"), "").unwrap();
        // A stand-in for scripts/build-native.sh: it answers only `--check`.
        let check = |code: u8| {
            let text = format!("[ \"$1\" = --check ] || exit 9\nexit {code}\n");
            std::fs::write(repo.join("scripts/build-native.sh"), text).unwrap();
        };
        check(0);
        assert!(Seed::new(repo.to_path_buf(), |_| None).is_ok());
        check(1);
        let fault = Seed::new(repo.to_path_buf(), |_| None).err().unwrap();
        assert!(fault.contains("run scripts/build-native.sh"), "{fault}");
        // A seed that runs every step on Python does not use the program.
        let off = |name: &str| (name == "CAREERBREW_NATIVE").then(|| OsString::from("off"));
        assert!(Seed::new(repo.to_path_buf(), off).is_ok());
    }

    #[test]
    fn on_ci_the_seed_stops_without_a_release_build() {
        let folder = tempfile::tempdir().unwrap();
        let seed = Seed {
            repo: folder.path().to_path_buf(),
            test_native: None,
            python_only: false,
            on_ci: true,
        };
        let fault = seed.cb(&["init"]).unwrap_err();
        assert!(fault.starts_with("no release program at "), "{fault}");
    }

    #[test]
    fn a_home_with_reports_stops_the_seed_and_stays_as_it_was() {
        let folder = tempfile::tempdir().unwrap();
        let reports = folder.path().join("career-ops/reports");
        std::fs::create_dir_all(&reports).unwrap();
        std::fs::write(reports.join("001-northwind.md"), "kept").unwrap();
        let fault = seed_reports(folder.path()).unwrap_err();
        assert!(fault.contains("career-ops/reports"), "{fault}");
        assert_eq!(std::fs::read_dir(&reports).unwrap().count(), 1);
        assert_eq!(
            std::fs::read_to_string(reports.join("001-northwind.md")).unwrap(),
            "kept"
        );
    }

    #[test]
    fn a_log_is_taken_only_inside_the_marked_runner_folder() {
        let folder = tempfile::tempdir().unwrap();
        let runner = folder.path().join("runner");
        std::fs::create_dir(&runner).unwrap();
        let ask = |path: &Path| {
            runner_log(
                |name| match name {
                    "E2E_LOGS" => Some(runner.clone().into_os_string()),
                    _ => Some(path.as_os_str().to_owned()),
                },
                "E2E_HANDOVERS",
            )
        };
        let inside = runner.join("us-00.handovers");
        assert_eq!(ask(&inside), None, "no mark");
        std::fs::write(runner.join(".e2e-runner"), "").unwrap();
        assert_eq!(ask(&inside), Some(inside.clone()));
        assert_eq!(ask(&folder.path().join("outside")), None);
        assert_eq!(ask(&runner.join("sub/outside")), None);
        std::os::unix::fs::symlink(folder.path().join("outside"), &inside).unwrap();
        assert_eq!(ask(&inside), None, "a link");
    }

    #[test]
    fn pinning_the_watcher_measure_keeps_the_other_fields() {
        let folder = tempfile::tempdir().unwrap();
        let home = folder.path().join("data");
        let key_file = folder.path().join("key");
        let key = |create| key_for_data(&home, &key_file, create);
        let store = Store::new(&home, true, &key);
        std::fs::create_dir_all(home.join("day")).unwrap();
        let path = home.join("day/watch.json");
        store
            .write_text(&path, r#"{"cpu_history": [780], "marker": "preserve"}"#)
            .unwrap();
        pin_watcher_cpu(&home, &key_file).unwrap();
        let text = store.read_text(&path, None, false).unwrap().unwrap();
        let state: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(state, json!({"cpu_history": [120], "marker": "preserve"}));
    }
}
