//! Local job-search reads and career-ops commands. An install maps npm
//! errors to CLI errors. A run exposes raw script exits, including 64,
//! so Python still runs scripts to avoid a second invocation.
use super::rust16::out;
use super::rust18::{peek_map_yaml, same_repo, zone_file_name};
use super::rust28b::start::which;
use super::Ctx;
use crate::handover::blame;
use crate::{args::Parsed, Outcome};
use careerbrew_career::search;
use careerbrew_setup::value::{from_canon, to_canon, yaml_read};
use careerbrew_vault::{
    canon::Canon,
    json_yaml::{json_line, json_write},
    transfer::Context,
};
use serde_json::{json, Value};
use std::{
    collections::BTreeSet,
    env, fs,
    io::{Read, Seek, SeekFrom, Write},
    os::unix::process::{CommandExt, ExitStatusExt},
    path::{Path, PathBuf},
    process::{Command, ExitStatus, Stdio},
    time::Duration,
};
use wait_timeout::ChildExt;

pub const STEP: super::Step = super::Step {
    id: "rust-19ops",
    commands: &[
        "jobs.levels",
        "jobs.market",
        "jobs.profession",
        "ops.coverage",
        "ops.mode",
        "ops.status",
        "ops.install",
        "ops.run",
    ],
    run,
};

/// career-ops scripts that serve a page until stopped: a web run refuses them.
const WEB_REFUSED: [&str; 3] = ["serve:dashboard", "ui", "capture:server"];
/// The longest a script runs from the web (`career_ops.WEB_SECONDS`).
const WEB_LIMIT: Duration = Duration::from_secs(900);

fn run(name: &str, args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    // cmd_ops guards the jobs group but logs the actual ops command.
    let machine = peek_map_yaml(&ctx.root.join("machine.yaml"))?;
    if let Some(role) = machine.get("role") {
        if let Some(message) = careerbrew_setup::machine::guard_decision("jobs", role.as_str()?) {
            return ctx.python_error(name, "roleerror", &message);
        }
    }
    let terms = ctx.say_terms()?;
    if name == "jobs.levels" {
        return levels(args, ctx, &terms);
    }
    if name == "jobs.market" {
        return super::jobs_market::run(args, ctx, &terms);
    }
    if name == "jobs.profession" {
        return super::jobs_profession::run(args, ctx, &terms);
    }
    if name == "ops.coverage" {
        if let Some(message) = missing_package(args) {
            return ctx.python_error(name, "filenotfounderror", &message);
        }
    }
    // What an install's `git` and `npm` printed, already redacted.
    let json_install = name == "ops.install" && args.flag("json");
    let web = std::env::var("CAREERBREW_NATIVE_VIA").is_ok_and(|via| via == "ui");
    let mut shown = (json_install || web).then(String::new);
    let result = dispatch(name, args, ctx, &terms, &mut shown)?;
    let mut answer = redacted(name, args, result, &terms)?;
    if let Some(progress) = shown {
        if json_install {
            answer.stderr.insert_str(0, &progress);
        } else {
            answer.stdout.insert_str(0, &progress);
        }
    }
    Some(answer)
}

/// Python's error for a `--checkout` folder with no `package.json`: the
/// first file `upstream_features` reads.
fn missing_package(args: &Parsed) -> Option<String> {
    let dir = args.text("checkout").filter(|dir| !dir.is_empty())?;
    let file = checkout_dir(dir, std::env::var_os("HOME"))?.join("package.json");
    match fs::metadata(&file) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        _ => return None,
    }
    let shown = super::pathlib_str(file.to_str()?);
    Some(format!(
        "[Errno 2] No such file or directory: {}",
        careerbrew_policy::approvals::py_repr(&shown)
    ))
}

fn redacted(name: &str, args: &Parsed, result: Outcome, terms: &[String]) -> Option<Outcome> {
    // A script writes its own output; there is nothing left to redact.
    if name == "ops.run" && result.stdout.is_empty() {
        return Some(result);
    }
    // Mode prints the path verbatim. The ops commands use print for JSON.
    if result.code != 2 && (name == "ops.mode" || args.flag("json")) {
        return Some(result);
    }
    // The whole text at once: a term can span lines.
    super::said(result, terms, super::Said::One)
}

fn dispatch(
    name: &str,
    args: &Parsed,
    ctx: &Ctx,
    terms: &[String],
    shown: &mut Option<String>,
) -> Option<Outcome> {
    if !same_repo() {
        return None;
    }
    let config = careerbrew_vault::checkout::program().join("config");
    let manifest = yaml_read(&fs::read_to_string(config.join("career-ops.yaml")).ok()?).ok()?;
    let features = manifest["features"].as_object()?;
    if name == "ops.coverage" {
        return coverage(args, &config, features);
    }
    let tag = manifest["tag"].as_str()?;
    let pin = manifest["commit"].as_str()?;
    let short = pin.get(..12)?;
    let home = checkout(tag, short)?;
    let installed = home.join("package.json").is_file();
    let data = ctx.root.join("career-ops");
    let marker = home.join(".career-ops-data");
    let points_here =
        || fs::read_to_string(&marker).is_ok_and(|s| s.trim() == data.to_str().unwrap_or_default());
    let missing = "career-ops is not installed; run `careerbrew ops install`";
    let mark = || {
        if !points_here() {
            // Writing through a link or into a folder stays with Python.
            if marker.symlink_metadata().is_ok_and(|m| !m.is_file()) {
                return blame("marker in the career-ops checkout is a link");
            }
            if fs::write(&marker, format!("{}\n", data.display())).is_err() {
                return Some(false);
            }
        }
        Some(true)
    };
    let status = |daily: Option<&Daily>| {
        let installed = home.join("package.json").is_file();
        let matches = installed && home.join(".git").exists() && git_head(&home)? == pin;
        let (node, ok) = node_version();
        let marked = installed && points_here();
        let code = i32::from(daily.is_some() && !(matches && ok));
        let text = if args.flag("json") {
            let mut result = json!({
                "tag": tag, "commit": pin, "installed": installed, "head_matches": matches,
                "home": home.to_str()?, "data_root": data.to_str()?, "data_marker": marked,
                "node": node, "node_ok": ok
            });
            if let Some(daily) = daily {
                result["daily_scan"] = daily.json.clone();
            }
            json_line(&to_canon(&result)).ok()?
        } else {
            let state = if !installed {
                "not installed"
            } else if matches {
                "installed"
            } else {
                "installed, NOT at the pinned commit"
            };
            let notice = if installed && !marked {
                " (the checkout does not point here yet: run careerbrew ops install)"
            } else {
                ""
            };
            let needs = if ok {
                String::new()
            } else {
                format!(" (needs {REQUIREMENT})")
            };
            let next = if installed {
                ""
            } else {
                "next: careerbrew ops install\n"
            };
            let daily = daily.map_or("", |daily| daily.text.as_str());
            format!("career-ops {tag} ({short}): {state}\n  code: {}\n  data: {}{notice}\n  node: {}{needs}\n{daily}{next}",home.display(),data.display(),node.as_deref().unwrap_or("missing"))
        };
        Some(out(text, code))
    };
    match name {
        "ops.run" => {
            let script = args.text("script")?;
            let Some(entry) = features.get(&format!("script:{script}")) else {
                return error(&format!("`{script}` is not a career-ops script in config/career-ops.yaml; see `careerbrew ops coverage`"));
            };
            if entry["via"] == "skip" {
                return error(&format!(
                    "careerbrew does not run `{script}`: {}",
                    entry["why"].as_str()?
                ));
            }
            if !installed {
                return error(missing);
            }
            run_script(script, args.list("args"), &home, &data)
        }
        "ops.mode" => {
            let mode = args.text("name")?;
            let hint = format!("run it with the career-ops checkout as the working folder; its .career-ops-data file sends every write to {}", data.display());
            if features
                .get(&format!("lang:{mode}"))
                .is_some_and(|v| v["via"] == "mode")
            {
                if !installed {
                    return error(missing);
                }
                if !mark()? {
                    return error("could not write the career-ops data marker");
                }
                let directory = home.join("modes").join(mode);
                let mut prompts = Vec::new();
                prompt_files(&directory, &mut prompts)?;
                prompts.sort();
                if prompts.is_empty() {
                    return error(&format!(
                        "{} has no prompts; run `careerbrew ops install`",
                        directory.display()
                    ));
                }
                let list = prompts
                    .iter()
                    .map(|p| p.to_str().map(|p| format!("{p}\n")))
                    .collect::<Option<String>>()?;
                return Some(out(format!("{list}{}", super::say_text(&hint, terms)), 0));
            }
            if features
                .get(&format!("mode:{mode}"))
                .and_then(|v| v["via"].as_str())
                != Some("mode")
            {
                return bad_mode(mode);
            }
            if !installed {
                return error(missing);
            }
            let modes = home.join("modes");
            let regional = modes.join("regional").join(format!("{mode}.md"));
            let path = if mode == "onboarding" {
                modes.join("_onboarding.md")
            } else if regional.is_file() {
                regional
            } else {
                modes.join(format!("{mode}.md"))
            };
            if !mark()? {
                return error("could not write the career-ops data marker");
            }
            if !path.is_file() {
                return error(&format!(
                    "{} is missing; run `careerbrew ops install`",
                    path.display()
                ));
            }
            Some(out(
                format!("{}\n{}", path.display(), super::say_text(&hint, terms)),
                0,
            ))
        }
        "ops.install" => {
            for (tool, package) in [("git", "git"), ("npm", "node")] {
                if which(tool).is_none() {
                    return error(&format!("career-ops needs {tool}. Run `brew install {package}`, then `careerbrew ops install` again"));
                }
            }
            let (node, ok) = node_version();
            if !ok {
                return error(&format!("career-ops needs {REQUIREMENT}; found {}. Install it (brew install node) and run `careerbrew ops install` again",node.as_deref().unwrap_or("None")));
            }
            if !installed {
                let upstream = manifest["upstream"].as_str()?;
                fs::create_dir_all(&home).ok()?;
                // From this write onward no exit may send the run to Python.
                if let Err(message) = fetch_checkout(&home, upstream, pin, terms, shown) {
                    return error(&message);
                }
            }
            let head = git_head(&home).unwrap_or_default();
            if head == pin {
                let marked = match mark() {
                    None if installed => return None,
                    marked => marked == Some(true),
                };
                if !marked {
                    return error("could not write the career-ops data marker");
                }
                // From the first write onward no exit may trigger a replay.
                if let Err(message) = install_dependencies(&home, &data, terms, shown) {
                    return error(&message);
                }
                return status(None).or_else(|| error("could not read the installed status"));
            }
            let found = match head.get(..head.len().min(12)) {
                Some("") | None => "no commit",
                Some(found) => found,
            };
            error(&format!("{} is at {found}, not the pinned {short} ({tag}); remove that folder and run `careerbrew ops install` again",home.display()))
        }
        "ops.status" => {
            // Python stops on a time zone it does not know.
            if zone_file_name(ctx).is_none() {
                // A damaged file, `TZ` or `/etc/localtime` can fail here too.
                let set = peek_map_yaml(&ctx.root.join("settings.yaml")).is_some_and(|s| {
                    s.get("timezone")
                        .and_then(|zone| zone.as_str())
                        .is_some_and(|zone| !zone.is_empty())
                });
                if set {
                    return blame("timezone setting is not a known zone");
                }
                return None;
            }
            let daily = match daily_scan(ctx, &data)? {
                Ok(daily) => daily,
                Err(stop) => return Some(stop),
            };
            let result = status(Some(&daily))?;
            fs::create_dir_all(ctx.root.join("jobs")).ok()?;
            Some(result)
        }
        _ => None,
    }
}

/// `career_ops.SCAN_TIMEOUT` and `SCAN_KEEP`.
const SCAN_TIMEOUT: Duration = Duration::from_secs(20 * 60);
const SCAN_KEEP: usize = 14;

/// The watcher's desktop notice.
type Notify = fn(&Path, &str) -> Option<()>;

/// The scan one watch turn owes: today's date and the runs kept so far.
struct Due {
    day: String,
    at: String,
    runs: Vec<Canon>,
}

/// `daily_scan` up to the run itself. None: a setting or record Python reads
/// another way. `Some(None)`: off, done today, or a corporate machine.
fn scan_due(ctx: &Ctx, store: &careerbrew_vault::store::Store<'_>) -> Option<Option<Due>> {
    let settings = store
        .read_yaml(&ctx.root.join("settings.yaml"), Canon::Null, false)
        .ok()?;
    if !careerbrew_vault::settings::saved_opt_in(
        "jobs_scan_daily",
        super::rust14::get(&settings, "jobs_scan_daily"),
    ) {
        return Some(None);
    }
    let machine = peek_map_yaml(&ctx.root.join("machine.yaml"))?;
    if let Some(role) = machine.get("role") {
        if careerbrew_setup::machine::guard_decision("jobs", role.as_str()?).is_some() {
            return Some(None);
        }
    }
    let path = ctx.root.join("jobs/daily-scan.json");
    let record = if path.exists() {
        store.read_json(&path, Canon::Null, false).ok()?
    } else {
        Canon::Map(Vec::new())
    };
    let Canon::Map(_) = &record else {
        return None;
    };
    let runs: Vec<Canon> = match super::rust14::get(&record, "runs") {
        None | Some(Canon::Null) => Vec::new(),
        Some(Canon::List(rows)) => rows
            .iter()
            .filter(|row| match super::rust14::get(row, "day") {
                None | Some(Canon::Null) => false,
                Some(Canon::Str(day)) => !day.is_empty(),
                Some(_) => true,
            })
            .cloned()
            .collect(),
        Some(_) => return None,
    };
    let now = super::rust18::py_now(ctx)?;
    let day = now.date_naive().to_string();
    let done = runs.last().is_some_and(
        |row| matches!(super::rust14::get(row, "day"), Some(Canon::Str(last)) if *last == day),
    );
    Some((!done).then(|| Due {
        at: careerbrew_career::when::iso_seconds(&now),
        day,
        runs,
    }))
}

/// Read before a watch turn writes: whether it can repeat today's scan.
pub(super) fn watch_scan_readable(ctx: &Ctx, store: &careerbrew_vault::store::Store<'_>) -> bool {
    scan_due(ctx, store).is_some()
}

/// `parse_receipt`: the counts of the scan's receipt line, or None.
fn scan_receipt(stdout: &str) -> Option<Vec<(&'static str, Option<i64>)>> {
    for line in careerbrew_day::splitlines(stdout).iter().rev() {
        let line = line.trim();
        if !line.starts_with('{') {
            continue;
        }
        let Ok(data) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        if !data["version"]
            .as_str()
            .is_some_and(|v| v.starts_with("careerops.scan.receipt@"))
        {
            continue;
        }
        let mut out: Vec<(&str, Option<i64>)> =
            ["scanned", "found", "filtered", "duplicates", "added"]
                .iter()
                .map(|name| (*name, data[*name].as_i64()))
                .collect();
        for (name, list) in [("errors", "errors"), ("boards_failed", "failed_boards")] {
            let count = data[list].as_array().map_or(0, Vec::len);
            out.push((name, i64::try_from(count).ok()));
        }
        return Some(out);
    }
    None
}

/// `npm run --silent scan -- --json`: its stdout and exit code, or the word
/// for why there is none.
fn run_scan(home: &Path, data: &Path, limit: Duration) -> Result<(Vec<u8>, i32), &'static str> {
    let mut sink = tempfile::tempfile().map_err(|_| "cannot-start")?;
    let mut command = Command::new("npm");
    command
        .args(["run", "--silent", "scan", "--", "--json"])
        .current_dir(home)
        .env("CAREER_OPS_ROOT", data)
        .stdin(Stdio::null())
        .stdout(sink.try_clone().map_err(|_| "cannot-start")?)
        .stderr(Stdio::null())
        .process_group(0);
    for name in ["HANDOFF", "PYTHON", "REASON", "REPO", "STDOUT_TTY"] {
        command.env_remove(format!("CAREERBREW_NATIVE_{name}"));
    }
    let mut child = command.spawn().map_err(|_| "cannot-start")?;
    // In the isolated timeout test, verify the actual wait argument before shortening it.
    #[cfg(test)]
    let limit = if std::env::var_os("SLOW_SCAN_TEST_HOME").is_some() {
        assert_eq!(limit, Duration::from_secs(1200));
        Duration::from_secs(1)
    } else {
        limit
    };
    let Some(status) = child.wait_timeout(limit).ok().flatten() else {
        if let Ok(group) = i32::try_from(child.id()) {
            // SAFETY: kill reads no memory; the group is the child's own.
            unsafe { libc::kill(-group, libc::SIGKILL) };
        }
        let _ = child.wait();
        return Err("timeout");
    };
    let code = status
        .code()
        .unwrap_or_else(|| -status.signal().unwrap_or(0));
    let mut output = Vec::new();
    sink.seek(SeekFrom::Start(0))
        .and_then(|_| sink.read_to_end(&mut output))
        .map_err(|_| "cannot-start")?;
    Ok((output, code))
}

/// `watch._daily_scan`: once a day when `jobs_scan_daily` is on. A failure is
/// recorded and never stops the turn.
pub(super) fn watch_scan(ctx: &Ctx, store: &careerbrew_vault::store::Store<'_>, notify: Notify) {
    let Some(Some(due)) = scan_due(ctx, store) else {
        return;
    };
    if record_scan(ctx, store, due, notify, SCAN_TIMEOUT).is_none() {
        // The turn goes on, so a row that the scan named must not stay.
        crate::handover::clear_blame();
        super::unowned::emit_fields(
            &ctx.root,
            "day.source.error",
            &[
                ("source_kind", Canon::Str("jobs-scan".into())),
                ("error", Canon::Str("oserror".into())),
                ("story", Canon::Str("us-126".into())),
            ],
        );
    }
}

/// What `watch._daily_scan` says about a run: nothing without a new posting.
fn scan_notice(added: Option<i64>) -> Option<String> {
    let added = added.filter(|n| *n != 0)?;
    Some(format!("Daily job scan: {added} new posting(s) passed your filters. Score them: careerbrew ops mode pipeline"))
}

fn record_scan(
    ctx: &Ctx,
    store: &careerbrew_vault::store::Store<'_>,
    due: Due,
    notify: Notify,
    limit: Duration,
) -> Option<()> {
    let config = careerbrew_vault::checkout::program().join("config");
    let manifest = yaml_read(&fs::read_to_string(config.join("career-ops.yaml")).ok()?).ok()?;
    let home = checkout(
        manifest["tag"].as_str()?,
        manifest["commit"].as_str()?.get(..12)?,
    )?;
    let text = |s: &str| Canon::Str(s.to_owned());
    let number = |n: i64| Canon::Int(n.into());
    let mut row = vec![(text("day"), text(&due.day)), (text("at"), text(&due.at))];
    let mut added = None;
    let ran = if home.join("package.json").is_file() {
        run_scan(&home, &ctx.root.join("career-ops"), limit)
    } else {
        Err("not-installed")
    };
    let (result, error) = match ran {
        Ok((output, code)) => {
            let receipt = scan_receipt(std::str::from_utf8(&output).ok()?);
            let count = |name: &str| {
                receipt
                    .as_ref()
                    .and_then(|r| r.iter().find(|(k, _)| *k == name))
                    .and_then(|(_, n)| *n)
            };
            added = count("added");
            let scanned = count("scanned").unwrap_or(0);
            let failed = count("boards_failed").unwrap_or(0);
            for (name, n) in receipt.iter().flatten() {
                row.push((text(name), n.map_or(Canon::Null, number)));
            }
            row.push((text("exit"), number(code.into())));
            match receipt {
                None => ("failed", Some("no-receipt")),
                Some(_) if scanned != 0 && failed >= scanned => ("failed", None),
                Some(_) => ("ok", None),
            }
        }
        Err(why) => ("failed", Some(why)),
    };
    row.push((text("result"), text(result)));
    if let Some(error) = error {
        row.push((text("error"), text(error)));
    }
    let mut runs = due.runs;
    runs.push(Canon::Map(row));
    runs.drain(..runs.len().saturating_sub(SCAN_KEEP));
    store
        .write_json(
            &ctx.root.join("jobs/daily-scan.json"),
            &Canon::Map(vec![(text("runs"), Canon::List(runs))]),
        )
        .ok()?;
    super::unowned::emit_fields(
        &ctx.root,
        "jobs.scan.daily",
        &[
            ("status", text(result)),
            ("error", error.map_or(Canon::Null, text)),
            ("added", added.map_or(Canon::Null, number)),
            ("story", text("us-126")),
        ],
    );
    if let Some(said) = scan_notice(added) {
        // The record is written: a notice that fails is not a failed scan.
        // The pop-up path redacts it.
        let _ = notify(&ctx.root, &said);
    }
    Some(())
}

/// `career_ops.run` in a terminal or a pipe: `npm run` on the careerbrew
/// data root, sharing this process's streams.
fn run_script(script: &str, args: &[String], home: &Path, data: &Path) -> Option<Outcome> {
    let args = match args.first() {
        Some(first) if first == "--" => &args[1..],
        _ => args,
    };
    let mut args = args.to_vec();
    if script == "liveness" {
        absolute_files(&mut args)?;
    }
    let mut command = Command::new("npm");
    command.args(["run", "--silent", script]);
    if !args.is_empty() {
        command.arg("--").args(&args);
    }
    command.current_dir(home).env("CAREER_OPS_ROOT", data);
    // The console's own hand-over settings are not the script's.
    for name in ["HANDOFF", "PYTHON", "REASON", "REPO", "STDOUT_TTY"] {
        command.env_remove(format!("CAREERBREW_NATIVE_{name}"));
    }
    let code = if std::env::var("CAREERBREW_NATIVE_VIA").is_ok_and(|via| via == "ui") {
        if WEB_REFUSED.contains(&script) {
            return error(&format!("`{script}` serves a page until you stop it, so the web app does not run it; run `careerbrew ops run {script}` in a terminal"));
        }
        let (text, code) = web_run(command, script, WEB_LIMIT)?;
        // The script has run: a failed write must not send it to Python.
        let _ = std::io::stdout().write_all(text.as_bytes());
        code
    } else {
        exit_code(command.status().ok()?)
    };
    Some(Outcome {
        stdout: String::new(),
        stderr: String::new(),
        // The console reads 64 as "run it in Python": never run a script twice.
        code: if code == crate::UNSUPPORTED { 1 } else { code },
        emit_event: true,
    })
}

/// What the web shows for a run, and its exit code: 124 past the limit, with
/// a line that says where to run it for longer.
fn web_run(command: Command, script: &str, limit: Duration) -> Option<(String, i32)> {
    let (output, status) = run_captured(command, limit)?;
    let mut text = String::from_utf8_lossy(&output)
        .replace("\r\n", "\n")
        .replace('\r', "\n");
    if status.is_none() {
        let seconds = limit.as_secs();
        text.push_str(&format!("\nstopped `{script}` after {seconds} s; run `careerbrew ops run {script}` in a terminal for a longer run\n"));
    }
    Some((text, status.map_or(124, exit_code)))
}

fn exit_code(status: ExitStatus) -> i32 {
    status
        .code()
        .unwrap_or_else(|| 128 + status.signal().unwrap_or(0))
}

/// `career_ops._run_in_group`: both streams in one file, in the order they were
/// written. At the limit the whole process group stops and there is no status.
fn run_captured(mut command: Command, limit: Duration) -> Option<(Vec<u8>, Option<ExitStatus>)> {
    let mut sink = tempfile::tempfile().ok()?;
    command
        // The web server writes its token to our stdin: not the script's to read.
        .stdin(Stdio::null())
        .stdout(sink.try_clone().ok()?)
        .stderr(sink.try_clone().ok()?)
        .process_group(0);
    let mut child = command.spawn().ok()?;
    let status = child.wait_timeout(limit).ok().flatten();
    if status.is_none() {
        if let Ok(group) = i32::try_from(child.id()) {
            // SAFETY: kill reads no memory; the group is the child's own.
            unsafe { libc::kill(-group, libc::SIGKILL) };
        }
        let _ = child.wait();
    }
    let mut output = Vec::new();
    let _ = sink
        .seek(SeekFrom::Start(0))
        .and_then(|_| sink.read_to_end(&mut output));
    Some((output, status))
}

/// `--file` paths stay relative to the caller's folder, not the checkout's.
fn absolute_files(args: &mut [String]) -> Option<()> {
    let here = env::current_dir().ok()?;
    for i in 0..args.len() {
        let (prefix, value) = match args[i].strip_prefix("--file=") {
            Some(value) => ("--file=", value.to_owned()),
            None if i > 0 && args[i - 1] == "--file" => ("", args[i].clone()),
            None => continue,
        };
        if value.trim().is_empty() || value.starts_with("--") {
            continue;
        }
        let full: PathBuf = here.join(value).components().collect();
        args[i] = format!("{prefix}{}", full.to_str()?);
    }
    Some(())
}

/// The prompts of a language folder: `rglob("*.md")` without the README and
/// the `_` files. A missing folder has none.
fn prompt_files(folder: &Path, out: &mut Vec<PathBuf>) -> Option<()> {
    let Ok(entries) = fs::read_dir(folder) else {
        return (!folder.exists()).then_some(());
    };
    for entry in entries {
        let entry = entry.ok()?;
        let path = entry.path();
        if entry.file_type().ok()?.is_dir() {
            prompt_files(&path, out)?;
        }
        let name = entry.file_name();
        let name = name.to_str()?;
        if name.ends_with(".md") && name != "README.md" && !name.starts_with('_') && path.is_file()
        {
            out.push(path);
        }
    }
    Some(())
}

/// The daily scan of `ops status` (`career_ops.scan_status`), as the JSON
/// value and as its text lines.
struct Daily {
    json: Value,
    text: String,
}

/// `date.fromisoformat(text.strip()[:10])`. `Some(None)` is a text it
/// rejects; None is another date spelling, which Python reads.
fn iso_day(text: &str) -> Option<Option<i64>> {
    let text: String = text.trim().chars().take(10).collect();
    let dashed = text.len() == 10
        && text.bytes().enumerate().all(|(i, c)| match i {
            4 | 7 => c == b'-',
            _ => c.is_ascii_digit(),
        });
    if dashed {
        return Some(search::day_number(&text).filter(|day| search::civil(*day) == text));
    }
    if text.bytes().take(4).filter(u8::is_ascii_digit).count() == 4 {
        return None;
    }
    Some(None)
}

/// `scan_lag`: postings added in the last week and the days each took.
fn scan_lag(text: &str, today: i64) -> Option<Vec<i64>> {
    let mut columns = [Some(1), Some(5), Some(8)];
    let mut lags = Vec::new();
    for (i, line) in careerbrew_day::splitlines(text).iter().enumerate() {
        let cells: Vec<&str> = line.split('\t').collect();
        if i == 0 && cells.first().is_some_and(|c| c.trim() == "url") {
            columns = ["first_seen", "status", "posted_at"]
                .map(|name| cells.iter().position(|c| *c == name));
            continue;
        }
        let [seen, status, posted] =
            columns.map(|column| column.and_then(|c| cells.get(c)).copied().unwrap_or(""));
        if !matches!(status.trim(), "" | "added") {
            continue;
        }
        if let (Some(seen), Some(posted)) = (iso_day(seen)?, iso_day(posted)?) {
            if (0..7).contains(&(today - seen)) {
                lags.push((seen - posted).max(0));
            }
        }
    }
    lags.sort_unstable();
    Some(lags)
}

fn daily_scan(ctx: &Ctx, data: &Path) -> Option<Result<Daily, Outcome>> {
    let settings = peek_map_yaml(&ctx.root.join("settings.yaml"))?;
    let on = settings
        .get("jobs_scan_daily")
        .is_some_and(|v| careerbrew_vault::settings::opt_in("jobs_scan_daily", v.as_bool()));
    let damaged = || {
        error("the saved daily scan record is damaged; remove jobs/daily-scan.json and let the next scan write it")
            .map(Err)
    };
    let path = ctx.root.join("jobs").join("daily-scan.json");
    let record = if path.exists() {
        let vault = Context::from_env().ok()?;
        let Ok(record) = vault.store().read_json(&path, Canon::Map(vec![]), false) else {
            return damaged();
        };
        from_canon(&record)
    } else {
        json!({})
    };
    let runs: Vec<&Value> = match record.get("runs") {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Array(rows)) => rows
            .iter()
            .filter(|row| match row.get("day") {
                None | Some(Value::Null) => false,
                Some(Value::String(day)) => !day.is_empty(),
                Some(_) => true,
            })
            .collect(),
        Some(_) => return damaged(),
    };
    let today = search::today(&ctx.root)?;
    let (mut ok_days, mut failed_days) = (0, 0);
    for row in &runs {
        let Some(day) = row["day"].as_str() else {
            return damaged();
        };
        if iso_day(day)?.is_some_and(|day| (0..7).contains(&(today - day))) {
            if row["result"] == "ok" {
                ok_days += 1;
            } else {
                failed_days += 1;
            }
        }
    }
    let mut text = format!(
        "  daily scan: {}\n",
        if on {
            "on"
        } else {
            "off (turn on: careerbrew config set jobs_scan_daily true)"
        }
    );
    let last = runs.last();
    if let Some(last) = last {
        let (Some(at), Some(result)) = (last["at"].as_str(), last["result"].as_str()) else {
            return damaged();
        };
        let got = match &last["added"] {
            Value::Number(n) if !n.is_f64() => format!("{n} new posting(s) passed the filters"),
            Value::Bool(_) => return damaged(),
            _ => match &last["error"] {
                Value::String(e) if !e.is_empty() => format!("error {e}"),
                Value::String(_) | Value::Null => "error unknown".to_owned(),
                _ => return damaged(),
            },
        };
        text.push_str(&format!("  last scan: {at} {result}: {got}\n"));
    }
    let history = data.join("data").join("scan-history.tsv");
    let lags = if history.is_file() {
        scan_lag(&String::from_utf8_lossy(&fs::read(history).ok()?), today)?
    } else {
        Vec::new()
    };
    let n = lags.len();
    let (median, shown) = if n == 0 {
        (Value::Null, "no dated postings yet".to_owned())
    } else {
        // `statistics.median`: the middle number, or the mean of two.
        let (median, value) = if n % 2 == 1 {
            (json!(lags[n / 2]), lags[n / 2] as f64)
        } else {
            let mean = (lags[n / 2 - 1] + lags[n / 2]) as f64 / 2.0;
            (json!(mean), mean)
        };
        let shown = format!(
            "median posting-to-scan lag {} day(s) over {n} posting(s)",
            search::fmt_g(value)?
        );
        (median, shown)
    };
    text.push_str(&format!(
        "  last 7 days: {ok_days} ok, {failed_days} failed; {shown}\n"
    ));
    Some(Ok(Daily {
        json: json!({
            "on": on, "last": last, "ok_days": ok_days, "failed_days": failed_days,
            "lag": {"postings": n, "median_days": median}
        }),
        text,
    }))
}

/// Python puts no limit on an install. A day ends one that hangs.
const INSTALL_LIMIT: Duration = Duration::from_secs(86_400);

/// The `step` of `career_ops.install`: a terminal run shares this process's
/// streams; a web run keeps the child's output, redacted as `say` does.
fn install_step(
    mut command: Command,
    what: &str,
    terms: &[String],
    shown: &mut Option<String>,
) -> Result<(), String> {
    let failed = || format!("could not run {what}");
    let exit = if let Some(shown) = shown {
        let (output, exit) = run_captured(command, INSTALL_LIMIT).ok_or_else(failed)?;
        let text = String::from_utf8_lossy(&output)
            .replace("\r\n", "\n")
            .replace('\r', "\n");
        if !text.is_empty() {
            let text = text.strip_suffix('\n').unwrap_or(&text);
            shown.push_str(&super::say_text(text, terms));
        }
        exit.ok_or_else(|| format!("{what} did not end"))?
    } else {
        command.status().map_err(|_| failed())?
    };
    if exit.success() {
        return Ok(());
    }
    let code = exit.code().unwrap_or_else(|| -exit.signal().unwrap_or(1));
    Err(format!("{what} failed with exit {code}"))
}

fn install_dependencies(
    home: &Path,
    data: &Path,
    terms: &[String],
    shown: &mut Option<String>,
) -> Result<(), String> {
    let mut command = Command::new("npm");
    command
        .args(["install", "--no-audit", "--no-fund", "--loglevel=error"])
        .env("CAREER_OPS_ROOT", data)
        .current_dir(home);
    install_step(command, "npm install", terms, shown)?;
    let asks = data.join("data/.community-asks");
    let disable = || -> std::io::Result<()> {
        fs::create_dir_all(&asks)?;
        let file = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(asks.join("off"))?;
        file.set_modified(std::time::SystemTime::now())
    };
    disable().map_err(|_| "could not disable community prompts".to_owned())
}

/// Fetch the exact pinned commit: it may be a fix that is ahead of the tag.
fn fetch_checkout(
    home: &Path,
    upstream: &str,
    pin: &str,
    terms: &[String],
    shown: &mut Option<String>,
) -> Result<(), String> {
    let mut step = |what: &str, args: &[&str]| {
        let mut command = Command::new("git");
        command.arg("-C").arg(home).args(args);
        install_step(command, what, terms, shown)
    };
    if !home.join(".git").exists() {
        step("git init", &["init", "--quiet"])?;
        step("git remote add", &["remote", "add", "origin", upstream])?;
    }
    step(
        "git fetch",
        &["fetch", "--quiet", "--depth", "1", "origin", pin],
    )?;
    step("git checkout", &["checkout", "--quiet", "FETCH_HEAD"])
}

fn error(message: &str) -> Option<Outcome> {
    Some(out(format!("error: {message} (breaks US-126)\n"), 2))
}
fn bad_mode(mode: &str) -> Option<Outcome> {
    error(&format!(
        "`{mode}` is not a career-ops mode careerbrew runs; see `careerbrew ops coverage`"
    ))
}

fn checkout(tag: &str, short: &str) -> Option<PathBuf> {
    let path = |key| {
        env::var_os(key)
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
    };
    let given = path("CAREERBREW_CAREER_OPS_DIR");
    let set = given.is_some();
    let home = if let Some(h) = given {
        h
    } else {
        let base = path("XDG_DATA_HOME").or_else(|| Some(path("HOME")?.join(".local/share")))?;
        base.join("careerbrew/career-ops")
            .join(format!("{tag}-{short}"))
    };
    // As Python's `Path`: no doubled or final slash and no `.` part.
    let mut home: PathBuf = home.components().collect();
    // As `expanduser`: a quoted `~/checkout` names a folder in the home.
    let expanded = home.to_str().filter(|_| set).and_then(|text| {
        let user = env::var("HOME").ok().filter(|h| h.starts_with('/'));
        crate::events::expand_user(text, user)
    });
    if let Some(expanded) = expanded {
        home = expanded.into();
    }
    match home.is_absolute() {
        true => Some(home),
        false if set => blame("is not a plain absolute path"),
        false => None,
    }
}

fn git_head(home: &Path) -> Option<String> {
    let output = Command::new("git")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .arg("-C")
        .arg(home)
        .args(["rev-parse", "HEAD"])
        .output()
        .ok()?;
    Some(String::from_utf8(output.stdout).ok()?.trim().to_owned())
}

const REQUIREMENT: &str = "Node 22.13+ on 22.x, or 23.4+";
fn node_version() -> (Option<String>, bool) {
    let parse = || {
        let output = Command::new("node").arg("--version").output().ok()?;
        if !output.status.success() {
            return None;
        }
        let stdout = String::from_utf8(output.stdout).ok()?;
        let version = stdout.trim();
        let mut parts = version.strip_prefix('v').unwrap_or(version).split('.');
        let major = parts.next()?.parse::<u32>().ok()?;
        let minor = parts.next()?.parse::<u32>().ok()?;
        parts.next()?.parse::<u32>().ok()?;
        parts.next().is_none().then_some((major, minor))
    };
    match parse() {
        Some((a, b)) => (
            Some(format!("{a}.{b}")),
            a == 22 && b >= 13 || (a, b) >= (23, 4),
        ),
        None => (None, false),
    }
}

/// The names of the `.md` files in a career-ops mode folder; none when the folder is absent.
fn mode_files(dir: &Path) -> Option<Vec<String>> {
    if !dir.is_dir() {
        return Some(Vec::new());
    }
    let mut names = Vec::new();
    for entry in fs::read_dir(dir).ok()? {
        let name = entry.ok()?.file_name().into_string().ok()?;
        if let Some(stem) = name.strip_suffix(".md") {
            if name != "README.md" {
                names.push(stem.to_owned());
            }
        }
    }
    Some(names)
}

/// Every user-facing feature of a career-ops checkout: npm scripts, routable modes, language mode sets.
/// The same list as `upstream_features` in `src/careerbrew/jobs/career_ops.py`.
fn upstream_features(checkout: &Path) -> Option<Vec<String>> {
    let package: Value =
        serde_json::from_str(&fs::read_to_string(checkout.join("package.json")).ok()?).ok()?;
    let mut found = BTreeSet::new();
    // Python stops, or reads another list, for other shapes.
    match package.as_object()?.get("scripts") {
        None | Some(Value::Null) => {}
        Some(scripts) => found.extend(
            scripts
                .as_object()?
                .keys()
                .map(|name| format!("script:{name}")),
        ),
    }
    let modes = checkout.join("modes");
    for name in mode_files(&modes)? {
        if !name.starts_with('_') {
            found.insert(format!("mode:{name}"));
        }
    }
    if modes.join("_onboarding.md").is_file() {
        found.insert("mode:onboarding".to_owned());
    }
    for name in mode_files(&modes.join("interview"))? {
        found.insert(format!("mode:interview/{name}"));
    }
    for name in mode_files(&modes.join("regional"))? {
        found.insert(format!("mode:{name}"));
    }
    for entry in fs::read_dir(&modes).ok()? {
        let entry = entry.ok()?;
        let name = entry.file_name().into_string().ok()?;
        let shared = [
            "interview",
            "regional",
            "heuristics",
            "oferta-signals",
            "pdf",
        ];
        if entry.path().is_dir() && !shared.contains(&name.as_str()) {
            found.insert(format!("lang:{name}"));
        }
    }
    Some(found.into_iter().collect())
}

/// `Path(dir).expanduser()`: `Path` drops `./` first, `~name` is that
/// account's home, and `~` without HOME is this account's. None for an
/// unknown account, where Python fails.
fn checkout_dir(dir: &str, home: Option<std::ffi::OsString>) -> Option<PathBuf> {
    let home = match home {
        Some(home) => PathBuf::from(home),
        None => careerbrew_vault::keyfile::current_user()?.1,
    };
    careerbrew_vault::keyfile::expand_user(&super::pathlib_str(dir), &home).ok()
}

/// `--write-lock`: the pinned feature list, replaced in one step. A write
/// that fails changes nothing, so Python can answer it.
fn write_lock(config: &Path, features: &[String]) -> Option<()> {
    use std::os::unix::fs::PermissionsExt;
    let lock = config.join("career-ops-features.txt");
    // As Python's `write_text`: through a link, keeping the mode.
    let (target, mode) = match fs::canonicalize(&lock) {
        Ok(target) => {
            let mode = fs::metadata(&target).ok()?.permissions();
            (target, Some(mode))
        }
        Err(_) if fs::symlink_metadata(&lock).is_err() => (lock, None),
        // A link to no file: Python creates the file it names.
        Err(_) => return None,
    };
    // Python stops on a lock it may not write, and a rename would replace it.
    if mode.as_ref().is_some_and(|mode| mode.mode() & 0o200 == 0) {
        return None;
    }
    let new = target.with_file_name(format!(".career-ops-features.{}", std::process::id()));
    let text = format!(
        "# Features of the pinned career-ops release (careerbrew ops coverage --checkout <dir> --write-lock).\n{}\n",
        features.join("\n")
    );
    let done = fs::write(&new, text)
        .and_then(|()| mode.map_or(Ok(()), |mode| fs::set_permissions(&new, mode)))
        .and_then(|()| fs::rename(&new, &target));
    if done.is_err() {
        let _ = fs::remove_file(&new);
        return None;
    }
    Some(())
}

fn coverage(
    args: &Parsed,
    config: &Path,
    mapping: &serde_json::Map<String, Value>,
) -> Option<Outcome> {
    // As Python: an empty value is no checkout, and `~` is expanded.
    let checkout = args.text("checkout").filter(|dir| !dir.is_empty());
    let listed: Vec<String> = match checkout {
        Some(dir) => {
            let found = upstream_features(&checkout_dir(dir, std::env::var_os("HOME"))?)?;
            if args.flag("write_lock") {
                write_lock(config, &found)?;
            }
            found
        }
        None if args.flag("write_lock") => {
            return Some(out("error: --write-lock needs --checkout\n".into(), 2))
        }
        None => fs::read_to_string(config.join("career-ops-features.txt"))
            .ok()?
            .lines()
            .filter(|s| !s.starts_with('#'))
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect(),
    };
    let features: Vec<&str> = listed.iter().map(String::as_str).collect();
    let have: BTreeSet<_> = features.iter().copied().collect();
    let known: BTreeSet<_> = mapping.keys().map(String::as_str).collect();
    let unmapped = have.difference(&known).copied().collect::<Vec<_>>();
    let stale = known.difference(&have).copied().collect::<Vec<_>>();
    let reachable = features
        .iter()
        .filter(|&&key| {
            matches!(
                mapping.get(key).and_then(|v| v["via"].as_str()),
                Some("run" | "mode")
            )
        })
        .count();
    let invalid = known
        .iter()
        .copied()
        .filter(|&key| {
            let entry = &mapping[key];
            match entry["via"].as_str() {
                Some("run" | "mode") => false,
                Some("skip") => !careerbrew_career::truthy(entry.get("why")),
                _ => true,
            }
        })
        .collect::<Vec<_>>();
    let total = features.len();
    let mapped = total - unmapped.len();
    let code = i32::from(!(unmapped.is_empty() && stale.is_empty() && invalid.is_empty()));
    let text = if args.flag("json") {
        json_line(&to_canon(&json!({"total":total,"mapped":mapped,"reachable":reachable,"unmapped":unmapped,"stale":stale,"invalid":invalid}))).ok()?
    } else {
        let mut text = String::new();
        for (key, items) in [
            ("unmapped", &unmapped),
            ("stale", &stale),
            ("invalid", &invalid),
        ] {
            for item in items {
                text.push_str(&format!("  {key:<9} {item}\n"));
            }
        }
        text.push_str(&format!("career-ops coverage: {mapped} of {total} features mapped, {reachable} reachable through careerbrew, {} unmapped\n",unmapped.len()));
        text
    };
    Some(out(text, code))
}

fn levels(args: &Parsed, ctx: &Ctx, terms: &[String]) -> Option<Outcome> {
    let companies = args.list("company");
    let fetched = !companies.is_empty();
    if fetched {
        if let Err(answer) = super::rust19levels::fetch(args, ctx, terms)? {
            return Some(answer);
        }
    }
    let mut wanted: Vec<_> = companies
        .iter()
        .map(|company| Canon::Str(super::rust19levels::slug_of(company)))
        .collect();
    let json_out = args.flag("json");
    let dir = ctx.root.join("jobs");
    // `levels.bands_path()` makes the folder, and Python stops when it cannot.
    if fs::create_dir_all(&dir).is_err() {
        return Some(super::rust19levels::refusal(
            super::rust19levels::NO_FOLDER,
            terms,
        ));
    }
    let vault = Context::from_env().ok()?;
    let (data, is_held) = match super::rust19levels::read_bands(&vault, ctx, terms) {
        Some(Ok(bands)) => bands,
        Some(Err(answer)) => return Some(answer),
        // A request has left the machine: this answer is never Python's.
        None if fetched => {
            return Some(out(
                super::say_text("the saved pay bands could not be read", terms),
                1,
            ))
        }
        None => return None,
    };
    if is_held {
        wanted = wanted.iter().map(super::rust19held::encode_value).collect();
    }
    Some(match show_bands(data, &wanted, json_out, is_held, terms) {
        Some(Ok(text)) => out(text, 0),
        // Python says why after the lines before the one it cannot encode.
        Some(Err((text, error))) => {
            let class = "unicodeencodeerror";
            let mut stop = super::rust14::cli_error(ctx, "jobs.levels", class, &error);
            stop.stdout.insert_str(0, &text);
            stop
        }
        None => super::rust19levels::refusal(super::rust19levels::BAND_ODD, terms),
    })
}

/// `cmd_jobs_levels` after the lookup: what it prints for the saved bands, or
/// what it printed and the error of a line it cannot encode. None for a row
/// that stops Python too.
fn show_bands(
    data: Canon,
    wanted: &[Canon],
    json_out: bool,
    is_held: bool,
    terms: &[String],
) -> Option<Result<String, (String, String)>> {
    let mut pairs = match data {
        Canon::Map(items) => items,
        _ => vec![],
    };
    pairs.retain(|(k, v)| matches!(v, Canon::Map(_)) && (wanted.is_empty() || wanted.contains(k)));
    if json_out {
        let json = json_write(&Canon::Map(pairs)).ok()?;
        let json = match is_held {
            true => super::rust19held::written(&json),
            false => json,
        };
        return Some(Ok(super::say_text(&json, terms)));
    }
    let str_of = |value: &Canon| super::rust19levels::str_in(value, is_held);
    let mut rows: Vec<(String, Canon)> = pairs
        .into_iter()
        .map(|(key, row)| (str_of(&key), row))
        .collect();
    rows.sort_by(|a, b| a.0.cmp(&b.0));
    let count = rows.len();
    // cmd_jobs_levels calls say once per row, even with a newline inside a field.
    let mut text = String::new();
    let mut failed = None;
    // False at the line Python cannot print: it reads nothing after that one.
    let mut say = |row: &str| {
        let line = if is_held {
            super::rust19held::printed(row, terms)
        } else {
            Ok(super::say_text(row, terms))
        };
        match line {
            Ok(line) => text.push_str(&line),
            Err(error) => failed = Some(error),
        }
        failed.is_none()
    };
    let header = say(&format!(
        "{count} compan{} with levels.fyi pay bands",
        if count == 1 { "y" } else { "ies" }
    ));
    'rows: for (key, row) in rows.into_iter().take_while(|_| header) {
        let word =
            |name: &str| from_canon_field(&row, name).map_or_else(|| "None".to_owned(), str_of);
        if !say(&format!("{key} ({}, {})", word("location"), word("family"))) {
            break;
        }
        // `band.get("levels") or []`: a text or a map that holds something
        // gives keys or letters, which have no `get`.
        let levels = match from_canon_field(&row, "levels") {
            Some(Canon::List(levels)) => levels.as_slice(),
            Some(Canon::Str(text)) if text.is_empty() => &[],
            Some(Canon::Map(map)) if map.is_empty() => &[],
            Some(Canon::Int(number)) if number.to_string() == "0" => &[],
            Some(Canon::Float(number)) if *number == 0.0 => &[],
            None | Some(Canon::Null) | Some(Canon::Bool(false)) => &[],
            _ => return None,
        };
        for item in levels {
            if !matches!(item, Canon::Map(_)) {
                return None;
            }
            let pay = dollars(match from_canon_field(item, "median")? {
                Canon::Float(number) => *number,
                Canon::Int(number) => number.to_string().parse().ok()?,
                Canon::Bool(flag) => f64::from(u8::from(*flag)),
                _ => return None,
            });
            let level = from_canon_field(item, "level").map_or_else(String::new, str_of);
            let name = match from_canon_field(item, "name") {
                None | Some(Canon::Null) | Some(Canon::Bool(false)) => String::new(),
                Some(Canon::Int(number)) if number.to_string() == "0" => String::new(),
                Some(Canon::Float(number)) if *number == 0.0 => String::new(),
                Some(Canon::List(list)) if list.is_empty() => String::new(),
                Some(Canon::Map(map)) if map.is_empty() => String::new(),
                Some(name) => str_of(name),
            };
            let label = format!("  {level} {name}");
            if !say(&format!(
                "{}: {pay} USD a year (median total pay)",
                label.trim_end()
            )) {
                break 'rows;
            }
        }
    }
    Some(match failed {
        Some(error) => Err((text, error)),
        None => Ok(text),
    })
}

fn from_canon_field<'a>(value: &'a Canon, name: &str) -> Option<&'a Canon> {
    match value {
        Canon::Map(pairs) => pairs
            .iter()
            .find(|(key, _)| matches!(key, Canon::Str(k) if k == name))
            .map(|(_, v)| v),
        _ => None,
    }
}

/// Python's `f"{number:,.0f}"`.
fn dollars(number: f64) -> String {
    if !number.is_finite() {
        return format!("{number}").to_lowercase();
    }
    let mut pay = format!("{:.0}", number.abs());
    let mut pos = pay.len();
    while pos > 3 {
        pos -= 3;
        pay.insert(pos, ',');
    }
    let sign = if number.is_sign_negative() { "-" } else { "" };
    format!("{sign}{pay}")
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_checkout_path_expands_as_python_expands_it() {
        let (name, own) = careerbrew_vault::keyfile::current_user().unwrap();
        let named = format!("~{name}/x");
        for (dir, home, want) in [
            ("./~/x", Some("/h"), PathBuf::from("/h/x")),
            ("~/x", None, own.join("x")),
            (named.as_str(), Some("/h"), own.join("x")),
            ("plain/x", Some("/h"), PathBuf::from("plain/x")),
        ] {
            let got = super::checkout_dir(dir, home.map(Into::into));
            assert_eq!(got, Some(want), "{dir}");
        }
    }

    #[test]
    fn the_scan_notice_says_what_python_says() {
        // What `watch._daily_scan` notified, recorded from Python by
        // `step_rust29f_changes::the_scan_notice_is_recorded`.
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/common/oracle/step_rust29f_changes.json"
        );
        let saved: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        for n in [0, 1, 2] {
            let python = saved["cases"][format!("scan-notice/{n}")]["answer"]
                .as_str()
                .unwrap();
            assert_eq!(super::scan_notice(Some(n)).unwrap_or_default(), python);
        }
        assert_eq!(super::scan_notice(None), None);
    }

    use super::*;

    #[test]
    fn a_captured_run_stops_the_whole_group_at_its_limit() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("grandchild.pid");
        let mut command = Command::new("sh");
        command
            .arg("-c")
            .arg("sleep 600 & echo $! > \"$0\"; echo scan started; wait")
            .arg(&file);
        let (text, code) = web_run(command, "scan", Duration::from_secs(2)).unwrap();
        assert_eq!(code, 124);
        assert_eq!(
            text,
            "scan started\n\nstopped `scan` after 2 s; run `careerbrew ops run scan` in a terminal for a longer run\n"
        );
        let pid: i32 = std::fs::read_to_string(&file)
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        // init reaps the grandchild once its parent is gone.
        let gone = (0..300).any(|_| {
            // SAFETY: signal 0 only asks whether the process exists.
            let alive = unsafe { libc::kill(pid, 0) } == 0;
            std::thread::sleep(Duration::from_millis(100));
            !alive
        });
        assert!(gone, "the script's own child outlived the stopped run");
    }

    #[test]
    fn the_lock_is_written_as_python_writes_it() {
        use std::os::unix::fs::{symlink, PermissionsExt};
        // The committed lock is Python's own output, so a checkout with
        // exactly its features must write the same bytes.
        // Read when run: an embedded file would be a build input.
        let shipped = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../config");
        let committed = std::fs::read_to_string(shipped.join("career-ops-features.txt")).unwrap();
        let checkout = tempfile::tempdir().unwrap();
        let modes = checkout.path().join("modes");
        std::fs::create_dir_all(&modes).unwrap();
        let mut scripts = serde_json::Map::new();
        for line in committed.lines().skip(1) {
            let file = match line.split_once(':').unwrap() {
                ("script", name) => {
                    scripts.insert(name.to_owned(), "node x.mjs".into());
                    continue;
                }
                ("lang", name) => format!("{name}/x.md"),
                ("mode", "onboarding") => "_onboarding.md".to_owned(),
                (_, name) => format!("{name}.md"),
            };
            let file = modes.join(file);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, "x\n").unwrap();
        }
        let package = serde_json::json!({ "scripts": scripts }).to_string();
        std::fs::write(checkout.path().join("package.json"), package).unwrap();

        let config = tempfile::tempdir().unwrap();
        let lock = config.path().join("career-ops-features.txt");
        let registry = crate::registry::Registry::load().unwrap();
        let dir = checkout.path().display().to_string();
        let words = ["--checkout".to_owned(), dir, "--write-lock".to_owned()];
        let args = crate::args::parse(&registry, "ops.coverage", &words).unwrap();
        let write = || coverage(&args, config.path(), &serde_json::Map::new()).is_some();
        let read = |path: &Path| std::fs::read_to_string(path).unwrap();
        let chmod = |path: &Path, mode| {
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
        };

        assert!(write());
        assert_eq!(read(&lock), committed);

        // A link stays a link, and the file it names keeps its mode.
        let real = config.path().join("real.txt");
        std::fs::rename(&lock, &real).unwrap();
        std::fs::write(&real, "old\n").unwrap();
        chmod(&real, 0o640);
        symlink(&real, &lock).unwrap();
        assert!(write());
        assert!(std::fs::symlink_metadata(&lock).unwrap().is_symlink());
        assert_eq!(read(&real), committed);
        let mode = std::fs::metadata(&real).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o640);

        // A read-only lock and a link to no file go to Python.
        std::fs::write(&real, "old\n").unwrap();
        chmod(&real, 0o400);
        assert!(!write());
        assert_eq!(read(&real), "old\n");
        chmod(&real, 0o640);
        std::fs::remove_file(&real).unwrap();
        assert!(!write());
        assert!(!real.exists());
    }

    #[test]
    fn coverage_reports_a_new_feature_a_dropped_one_and_a_skip_without_a_reason() {
        let config = tempfile::tempdir().unwrap();
        let listed = "# release\nscript:new\nscript:scan\nscript:star\n";
        std::fs::write(config.path().join("career-ops-features.txt"), listed).unwrap();
        let mapping = serde_json::json!({
            "script:scan": {"via": "run"},
            "script:star": {"via": "skip"},
            "script:dropped": {"via": "run"},
        });
        let registry = crate::registry::Registry::load().unwrap();
        let args = crate::args::parse(&registry, "ops.coverage", &["--json".to_owned()]).unwrap();
        let got = coverage(&args, config.path(), mapping.as_object().unwrap()).unwrap();
        assert_eq!(got.code, 1);
        let got: serde_json::Value = serde_json::from_str(&got.stdout).unwrap();
        assert_eq!(
            got,
            serde_json::json!({
                "total": 3, "mapped": 2, "reachable": 1,
                "unmapped": ["script:new"],
                "stale": ["script:dropped"],
                "invalid": ["script:star"],
            })
        );
    }

    #[test]
    fn a_watch_turn_sends_the_scan_notice() {
        // The install and `npm` come from the environment, so the test runs
        // again in a child with a home of its own.
        let Ok(dir) = std::env::var("NOTICE_TEST_HOME") else {
            use std::os::unix::fs::PermissionsExt;
            let home = tempfile::tempdir().unwrap();
            let at = |rel: &str| home.path().join(rel);
            for folder in ["records", "checkout", "bin"] {
                std::fs::create_dir_all(at(folder)).unwrap();
            }
            std::fs::write(at("checkout/package.json"), "{}").unwrap();
            let receipt = r#"{"version":"careerops.scan.receipt@1","scanned":4,"added":3}"#;
            std::fs::write(at("bin/npm"), format!("#!/bin/sh\necho '{receipt}'\n")).unwrap();
            let run = std::fs::Permissions::from_mode(0o700);
            std::fs::set_permissions(at("bin/npm"), run).unwrap();
            let status = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", std::thread::current().name().unwrap()])
                .env_clear()
                .env("HOME", home.path())
                .env("PATH", format!("{}:/usr/bin:/bin", at("bin").display()))
                .env("NOTICE_TEST_HOME", home.path())
                .env("CAREERBREW_HOME", at("records"))
                // Python expands `~` and drops the final slash.
                .env("CAREERBREW_CAREER_OPS_DIR", "~/checkout/")
                .status()
                .unwrap();
            assert!(status.success());
            let said = std::fs::read_to_string(at("said")).unwrap();
            assert_eq!(said, super::scan_notice(Some(3)).unwrap());
            return;
        };
        fn say(_: &std::path::Path, text: &str) -> Option<()> {
            let dir = std::env::var_os("NOTICE_TEST_HOME")?;
            std::fs::write(std::path::Path::new(&dir).join("said"), text).ok()
        }
        let root = std::path::Path::new(&dir).join("records");
        std::fs::write(root.join(".plaintext"), "").unwrap();
        std::fs::write(root.join("settings.yaml"), "jobs_scan_daily: true\n").unwrap();
        let env = crate::Env {
            columns: None,
            stdout_is_terminal: false,
            caps: crate::events::Caps::from_env(|_| None),
        };
        let reg = crate::registry::Registry::load().unwrap();
        let ctx = Ctx {
            reason: Default::default(),
            root: root.clone(),
            env: &env,
            reg: &reg,
        };
        let keys = |_: bool| -> Result<String, careerbrew_vault::atomic::StoreError> {
            unreachable!("plain files need no key")
        };
        let store = careerbrew_vault::store::Store::new(&root, false, &keys);
        watch_scan(&ctx, &store, say);
    }

    #[test]
    fn a_scan_past_its_limit_is_killed_and_named_timeout() {
        assert_eq!(super::SCAN_TIMEOUT.as_secs(), 1200);
        // The install and `npm` come from the environment, so the test runs
        // again in a child with a home of its own.
        let Ok(dir) = std::env::var("SLOW_SCAN_TEST_HOME") else {
            use std::os::unix::fs::PermissionsExt;
            let home = tempfile::tempdir().unwrap();
            let at = |rel: &str| home.path().join(rel);
            for folder in ["records", "checkout", "bin"] {
                std::fs::create_dir_all(at(folder)).unwrap();
            }
            // `ran` shows that the run happened; `late`, that a second
            // process outlived the kill of the group.
            let script = "#!/bin/sh\n: >\"$HOME/ran\"\n(sleep 4; : >\"$HOME/late\") &\nsleep 30\n";
            std::fs::write(at("bin/npm"), script).unwrap();
            let run = std::fs::Permissions::from_mode(0o700);
            std::fs::set_permissions(at("bin/npm"), run).unwrap();
            let status = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", std::thread::current().name().unwrap()])
                .env_clear()
                .env("HOME", home.path())
                .env("PATH", format!("{}:/usr/bin:/bin", at("bin").display()))
                .env("SLOW_SCAN_TEST_HOME", home.path())
                .env("CAREERBREW_HOME", at("records"))
                .env("CAREERBREW_CAREER_OPS_DIR", at("checkout"))
                .status()
                .unwrap();
            assert!(status.success());
            assert!(at("ran").exists());
            std::thread::sleep(std::time::Duration::from_secs(5));
            assert!(!at("late").exists());
            return;
        };
        let root = std::path::Path::new(&dir).join("records");
        std::fs::write(root.join(".plaintext"), "").unwrap();
        std::fs::write(root.join("settings.yaml"), "jobs_scan_daily: true\n").unwrap();
        let env = crate::Env {
            columns: None,
            stdout_is_terminal: false,
            caps: crate::events::Caps::from_env(|_| None),
        };
        let reg = crate::registry::Registry::load().unwrap();
        let ctx = Ctx {
            reason: Default::default(),
            root: root.clone(),
            env: &env,
            reg: &reg,
        };
        let keys = |_: bool| -> Result<String, careerbrew_vault::atomic::StoreError> {
            unreachable!("plain files need no key")
        };
        let store = careerbrew_vault::store::Store::new(&root, false, &keys);
        std::env::set_var("CAREERBREW_NOW", "2026-12-28T09:00:00+00:00");
        watch_scan(&ctx, &store, |_, _| panic!("unexpected notice"));
        let first = daily_scan(&ctx, &root.join("career-ops"))
            .unwrap()
            .ok()
            .unwrap()
            .json;
        assert_eq!(first["last"]["result"], "failed");
        assert_eq!(first["last"]["error"], "not-installed");
        std::fs::write(
            std::path::Path::new(&dir).join("checkout/package.json"),
            "{}",
        )
        .unwrap();
        std::env::set_var("CAREERBREW_NOW", "2026-12-29T09:00:00+00:00");
        watch_scan(&ctx, &store, |_, _| panic!("unexpected notice"));
        let status = daily_scan(&ctx, &root.join("career-ops"))
            .unwrap()
            .ok()
            .unwrap()
            .json;
        assert_eq!(status["last"]["result"], "failed");
        assert_eq!(status["last"]["error"], "timeout");
        assert_eq!(status["on"], true);
        assert_eq!(status["last"]["day"], "2026-12-29");
        assert_eq!(status["ok_days"], 0);
        assert_eq!(status["failed_days"], 2);
    }

    #[test]
    fn a_corporate_machine_owes_no_daily_scan() {
        // `scan_due` reads the machine role from this process's home, so the
        // test runs again in a child with a home of its own.
        let Ok(dir) = std::env::var("SCAN_TEST_HOME") else {
            let home = tempfile::tempdir().unwrap();
            std::fs::create_dir_all(home.path().join("records")).unwrap();
            let status = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", std::thread::current().name().unwrap()])
                .env_clear()
                .env("HOME", home.path())
                .env("SCAN_TEST_HOME", home.path())
                .env("CAREERBREW_HOME", home.path().join("records"))
                .status()
                .unwrap();
            assert!(status.success());
            assert!(home.path().join("records/machine.yaml").exists());
            return;
        };
        let root = std::path::Path::new(&dir).join("records");
        std::fs::write(root.join(".plaintext"), "").unwrap();
        std::fs::write(root.join("settings.yaml"), "jobs_scan_daily: true\n").unwrap();
        let env = crate::Env {
            columns: None,
            stdout_is_terminal: false,
            caps: crate::events::Caps::from_env(|_| None),
        };
        let reg = crate::registry::Registry::load().unwrap();
        let ctx = Ctx {
            reason: Default::default(),
            root: root.clone(),
            env: &env,
            reg: &reg,
        };
        let keys = |_: bool| -> Result<String, careerbrew_vault::atomic::StoreError> {
            unreachable!("plain files need no key")
        };
        let store = careerbrew_vault::store::Store::new(&root, false, &keys);
        assert!(scan_due(&ctx, &store).unwrap().is_some());
        std::fs::write(root.join("machine.yaml"), "role: corporate\n").unwrap();
        assert!(scan_due(&ctx, &store).unwrap().is_none());
        let checkout = std::path::Path::new(&dir).join("checkout");
        std::fs::create_dir(&checkout).unwrap();
        std::fs::write(checkout.join("package.json"), "{}").unwrap();
        let npm = checkout.join("npm");
        std::fs::write(&npm, "#!/bin/sh\n: > ran\n").unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&npm, std::fs::Permissions::from_mode(0o700)).unwrap();
        std::env::set_var("CAREERBREW_CAREER_OPS_DIR", &checkout);
        std::env::set_var("PATH", &checkout);
        watch_scan(&ctx, &store, |_, _| panic!("corporate scan notice"));
        assert!(!checkout.join("ran").try_exists().unwrap());
        assert!(!root.join("jobs/daily-scan.json").try_exists().unwrap());
    }
}
