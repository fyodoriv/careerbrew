//! Repository checkup orchestration. Use the existing section commands until
//! their replacement and the native CLI have passed the migration gates.
use std::{
    collections::BTreeMap,
    env, fs,
    io::{self, Read, Seek, Write},
    path::{Path, PathBuf},
    process::{Command, ExitCode, Stdio},
};

fn report(action: &str, args: &[&std::ffi::OsStr]) -> io::Result<bool> {
    let run = |cmd: &mut Command| {
        if action == "enabled" {
            cmd.stdout(Stdio::null()).stderr(Stdio::null());
        }
        cmd.arg(action).args(args).status()
    };
    let status = run(Command::new("bash").args(["scripts/native.sh", "__report-html"]))?;
    // Only 64 promises the renderer has written nothing. Never retry a failed write.
    if status.code() == Some(64) {
        return Ok(run(python().args(["-m", "careerbrew.report"]))?.success());
    }
    Ok(status.success())
}

fn python() -> Command {
    if Path::new(".venv/bin/python").is_file() {
        Command::new(".venv/bin/python")
    } else {
        let mut cmd = Command::new("uv");
        cmd.args(["run", "--quiet", "python"]);
        cmd
    }
}

fn history() -> Command {
    let mut cmd = Command::new("cargo");
    cmd.args([
        "run",
        "--quiet",
        "--locked",
        "-p",
        "careerbrew-cli",
        "--bin",
        "checkup-runs",
        "--",
    ]);
    cmd
}

fn capture(command: &mut Command) -> io::Result<(i32, Vec<u8>)> {
    let mut file = tempfile::tempfile()?;
    let status = command
        .stdout(file.try_clone()?)
        .stderr(file.try_clone()?)
        .status()?;
    file.rewind()?;
    let mut text = vec![];
    file.read_to_end(&mut text)?;
    Ok((status.code().unwrap_or(1), text))
}

fn skill(var: &str, default: &str) -> PathBuf {
    env::var_os(var)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(env::var_os("HOME").unwrap_or_default())
                .join(".claude/skills")
                .join(default)
        })
}

fn broken() -> Vec<u8> {
    let Ok(events) = fs::read_to_string(".metrics/events.jsonl") else {
        return b"no events yet\n".to_vec();
    };
    let mut tally = BTreeMap::new();
    for line in events.lines().filter(|s| s.contains(r#""ok":false"#)) {
        for rest in line.split(r#""story":""#).skip(1) {
            if let Some((story, _)) = rest.split_once('"') {
                if !story.is_empty() {
                    *tally.entry(story).or_insert(0) += 1
                }
            }
        }
    }
    if tally.is_empty() {
        return b"none\n".to_vec();
    }
    let mut counts: Vec<_> = tally.into_iter().map(|(story, n)| (n, story)).collect();
    counts.sort_unstable();
    let width = if cfg!(target_os = "macos") { 4 } else { 7 };
    let mut out = String::new();
    for (count, story) in counts.into_iter().rev() {
        out += &format!("{count:width$} \"story\":\"{story}\"\n")
    }
    out += "-> each one is a P0 task\n";
    out.into_bytes()
}

fn execute(id: &str, cmd: &str, pages: bool) -> io::Result<(i32, Vec<u8>)> {
    match id {
        "last-run" => {
            let mut text = match history().args(["last", "careerbrew", "."]).output() {
                Ok(out) if out.status.success() => out.stdout,
                _ => b"checkup history unavailable".to_vec(),
            };
            while text.last() == Some(&b'\n') {
                text.pop();
            }
            text.push(b'\n');
            if pages {
                io::stderr().write_all(&text)?
            }
            Ok((0, text))
        }
        "open-work-skill" => {
            let script = skill("WRAP_UP_SKILL", "wrap-up").join("scripts/open-work.sh");
            if script.is_file() {
                let (rc, mut text) = capture(Command::new("bash").arg(script).arg("."))?;
                if rc != 0 {
                    text.extend_from_slice(b"-> finish these first: conflicts, red checks, review comments, then merge (wrap-up skill, \"Continue open work\")\n");
                    return Ok((1, text));
                }
                Ok((0, text))
            } else {
                let (_, mut text) = capture(Command::new("git").args(["status", "--short"]))?;
                text.extend_from_slice(b"(wrap-up skill not installed; showed git status; open PRs are listed above)\n");
                Ok((0, text))
            }
        }
        "broken-stories" => Ok((0, broken())),
        "telemetry" => {
            // Only the read-only brief belongs on a shareable page, never launcher diagnostics.
            let out = Command::new("bash")
                .args(["scripts/native.sh", "__telemetry-brief"])
                .output()?;
            if out.status.success() && out.stdout.starts_with(b"telemetry: ") {
                Ok((0, out.stdout))
            } else {
                Ok((1, b"telemetry: no line from this careerbrew program; run: careerbrew telemetry status\n".to_vec()))
            }
        }
        "p0" => {
            let (rc, text) = capture(Command::new("gh").args([
                "issue",
                "list",
                "--label",
                "tasks.md",
                "--label",
                "priority/P0",
                "--state",
                "open",
                "--limit",
                "100",
                "--json",
                "number,title",
                "--jq",
                r#".[] | "- #\(.number) \(.title)""#,
            ]))?;
            if rc == 0 {
                return Ok((0, text));
            }
            let message = String::from_utf8_lossy(&text);
            Ok((
                1,
                format!(
                    "could not list P0 task issues: {}\n",
                    message.lines().next().unwrap_or_default()
                )
                .into_bytes(),
            ))
        }
        "audit" => {
            let dir = skill("NEW_PROJECT_SKILL", "new-project");
            let audit = dir.join("scripts/audit-due.sh");
            if let Ok((rc, mut text)) = capture(Command::new(audit).arg(".")) {
                if rc == 0 {
                    text.extend(
                        format!(
                            "-> run it: {}/references/requirements-map.md, section 4\n",
                            dir.display()
                        )
                        .bytes(),
                    )
                }
                Ok((0, text))
            } else {
                Ok((0, b"new-project skill not installed; skipped\n".to_vec()))
            }
        }
        _ => capture(&mut Command::new(cmd)),
    }
}

fn run() -> io::Result<bool> {
    if env::var("CHECKUP_LOCAL_GATE").as_deref() == Ok("1") {
        return Err(io::Error::other(
            "repo-checkup only supports the hosted gate",
        ));
    }
    let pages = report("enabled", &[]).unwrap_or(false);
    let logs = tempfile::tempdir()?;
    let mut ok = true;
    let sections = [
        (
            "last-run",
            "Last checkup on this machine",
            "cargo run --quiet --locked -p careerbrew-cli --bin checkup-runs -- last careerbrew",
            false,
        ),
        (
            "open-prs",
            "Open pull requests (finish these first)",
            "scripts/open-prs.sh",
            true,
        ),
        (
            "open-work-skill",
            "Open work (unmerged branches, uncommitted files)",
            "wrap-up skill: scripts/open-work.sh",
            true,
        ),
        ("health", "Health", "scripts/doctor.sh", true),
        (
            "gate",
            "Gate (the hosted checks on main)",
            "scripts/hosted-gate.sh",
            true,
        ),
        (
            "broken-stories",
            "Broken stories (failed events by story)",
            "grep '\"ok\":false' .metrics/events.jsonl",
            false,
        ),
        ("speed", "Speed", "scripts/metrics.sh", false),
        (
            "telemetry",
            "Telemetry on this machine",
            "telemetry.brief() (the telemetry status summary line; no id, no endpoint)",
            false,
        ),
        (
            "open-work",
            "Open work (PRs, branches, unpushed or uncommitted changes)",
            "scripts/open-work.sh",
            false,
        ),
        (
            "p0",
            "Open P0 tasks",
            "gh issue list --label tasks.md --label priority/P0 --state open",
            false,
        ),
        (
            "audit",
            "Monthly requirements audit",
            "new-project skill: scripts/audit-due.sh",
            false,
        ),
    ];
    let mut saved = vec![];
    for (index, (id, title, cmd, required)) in sections.into_iter().enumerate() {
        let base = logs.path().join(format!("{:02}-{id}", index + 1));
        if pages {
            eprintln!(".. {title}")
        } else {
            println!("\n== {title}")
        }
        let (code, body) = execute(id, cmd, pages)
            .unwrap_or_else(|_| (1, format!("could not run {id}\n").into_bytes()));
        if !pages {
            io::stdout().write_all(&body)?
        }
        for (ext, value) in [("title", title), ("cmd", cmd), ("rc", &code.to_string())] {
            fs::write(base.with_extension(ext), format!("{value}\n"))?;
        }
        fs::write(base.with_extension("log"), &body)?;
        if required && code != 0 {
            ok = false
        }
        saved.push((title, body));
    }
    let _ = history()
        .args([
            "record",
            "careerbrew",
            if ok { "green" } else { "blocked" },
            ".",
        ])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    if pages {
        let rendered = report(
            "html",
            &[
                "careerbrew checkup".as_ref(),
                logs.path().as_os_str(),
                ".metrics/checkup.html".as_ref(),
                (if ok { "0" } else { "1" }).as_ref(),
            ],
        );
        if rendered.unwrap_or(false) {
            return Ok(ok);
        }
        eprintln!("checkup: could not write the run page; the section text follows");
        for (title, body) in saved {
            println!("\n== {title}");
            io::stdout().write_all(&body)?;
        }
    }
    println!(
        "\ncheckup: {}",
        if ok {
            "healthy"
        } else {
            "needs work (see above)"
        }
    );
    Ok(ok)
}
fn main() -> ExitCode {
    match run() {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(e) => {
            eprintln!("repo-checkup: {e}");
            ExitCode::FAILURE
        }
    }
}
