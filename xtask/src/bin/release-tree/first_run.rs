//! S17 runs the selected tree's checks in a disposable checkout.
use super::{Finding, Tree};
use regex::Regex;
use serde_json::Value;
use std::{
    env,
    ffi::OsString,
    fs,
    io::{BufRead, BufReader},
    os::unix::process::CommandExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::Duration,
};
use wait_timeout::ChildExt;

const STEPS: &[&[&str]] = &[
    &["scripts/check-docs.sh"],
    &["scripts/setup.sh"],
    &["scripts/doctor.sh"],
    &["scripts/check.sh", "fast"],
];

fn ran(mut command: Command, limit: Duration) -> bool {
    let Ok(mut child) = command.process_group(0).spawn() else {
        return false;
    };
    let status = child.wait_timeout(limit);
    // The group can still hold background jobs after its leader exits.
    unsafe {
        libc::kill(-(child.id() as libc::pid_t), libc::SIGKILL);
    }
    if !matches!(status, Ok(Some(_))) {
        let _ = child.wait();
    }
    status.is_ok_and(|s| s.is_some_and(|s| s.success()))
}

fn failed_steps(root: &Path) -> String {
    let Ok(log) = fs::File::open(root.join(".metrics/events.jsonl")) else {
        return String::new();
    };
    let id = Regex::new(r"^[a-z0-9-]{1,40}$").unwrap();
    let mut names = vec![];
    for line in BufReader::new(log).split(b'\n').map_while(Result::ok) {
        let Ok(row) = serde_json::from_slice::<Value>(&line) else {
            continue;
        };
        if row["event"] == "check.step" && row["ok"] == false {
            if let Some(name) = row["name"].as_str().filter(|n| id.is_match(n)) {
                if !names.iter().any(|old| old == name) {
                    names.push(name.to_owned());
                }
            }
        }
    }
    if names.is_empty() {
        String::new()
    } else {
        format!("({})", names.join("+"))
    }
}

fn scratch(tree: &Tree, steps: &[&[&str]], limit: Duration) -> std::io::Result<Finding> {
    let tmp = tempfile::tempdir()?;
    let base = tmp.path().canonicalize()?;
    let root = base.join("tree");
    let home = base.join("home");
    tree.export(&root)?;
    fs::create_dir(&home)?;
    let command = |tool: &str, args: &[&str]| {
        let mut cmd = Command::new(tool);
        cmd.current_dir(&root)
            .args(args)
            .env_clear()
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        cmd.envs(env::vars_os().filter(|(key, _)| {
            let k = key.as_encoded_bytes();
            ![
                b"GIT_".as_slice(),
                b"CAREERBREW_",
                b"PUBLIC_READINESS",
                b"OSS_READINESS",
                b"XDG_",
            ]
            .iter()
            .any(|prefix| k.starts_with(prefix))
                && !matches!(k, b"BASH_ENV" | b"ENV" | b"VIRTUAL_ENV")
        }));
        cmd.env("HOME", &home)
            .env("CAREERBREW_BIN_DIR", base.join("bin"));
        for (key, folder) in [
            ("XDG_CONFIG_HOME", ".config"),
            ("XDG_CACHE_HOME", ".cache"),
            ("XDG_DATA_HOME", ".local/share"),
            ("XDG_STATE_HOME", ".local/state"),
        ] {
            cmd.env(key, home.join(folder));
        }
        for (key, folder) in [("CARGO_HOME", ".cargo"), ("RUSTUP_HOME", ".rustup")] {
            if let Some(path) = env::var_os(key)
                .filter(|p| !p.is_empty())
                .map(PathBuf::from)
                .or_else(|| env::var_os("HOME").map(|p: OsString| Path::new(&p).join(folder)))
                .filter(|p| p.is_dir())
            {
                cmd.env(key, path);
            }
        }
        cmd
    };
    for args in [
        &["init", "-q", "--template="][..],
        &["config", "maintenance.auto", "false"],
        &["config", "gc.auto", "0"],
        &["add", "-A"],
        &[
            "-c",
            "user.name=release-check",
            "-c",
            "user.email=release-check@example.com",
            "-c",
            "core.hooksPath=/dev/null",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "-q",
            "-m",
            "release tree",
        ],
    ] {
        if !ran(command("git", args), Duration::from_secs(300)) {
            return Ok((
                "error",
                0,
                "the scratch copy could not become a git repository".into(),
            ));
        }
    }
    let failed: Vec<_> = steps
        .iter()
        .enumerate()
        .filter_map(|(i, command_args)| {
            let (tool, args) = command_args.split_first().unwrap();
            if ran(command(tool, args), limit) {
                return None;
            }
            let tail = if *tool == "scripts/check.sh" {
                failed_steps(&root)
            } else {
                String::new()
            };
            Some(format!(
                "{}:{}{tail}",
                i + 1,
                tool.strip_prefix("scripts/").unwrap_or(tool)
            ))
        })
        .collect();
    let n = steps.len();
    Ok(if !failed.is_empty() {
        (
            "fail",
            failed.len(),
            format!("commands={n} failed={}", failed.join(",")),
        )
    } else if n == STEPS.len() {
        ("pass", 0, format!("commands={n}"))
    } else {
        (
            "unmeasured",
            0,
            "self-checks pass; setup, doctor and the fast gate run only with --first-run".into(),
        )
    })
}

pub(super) fn check(tree: &Tree, full: bool) -> Finding {
    let steps = if full { STEPS } else { &STEPS[..1] };
    let raw = env::var_os("PUBLIC_READINESS_STEP_SECONDS").unwrap_or_default();
    let limit = if raw.is_empty() {
        if full {
            3600
        } else {
            300
        }
    } else {
        let Some(value) = raw
            .to_str()
            .filter(|s| s.bytes().all(|b| b.is_ascii_digit()))
            .and_then(|s| s.parse::<u64>().ok())
            .filter(|n| *n > 0)
        else {
            return (
                "error",
                0,
                "PUBLIC_READINESS_STEP_SECONDS is not a positive whole number".into(),
            );
        };
        value
    };
    let absent = steps
        .iter()
        .filter(|s| !tree.files.contains_key(s[0]))
        .count();
    if absent != 0 {
        return (
            "error",
            absent,
            "a first-run command is not in the tree".into(),
        );
    }
    let links = steps
        .iter()
        .filter(|s| tree.files[s[0]].mode == "120000")
        .count();
    if links != 0 {
        return (
            "error",
            links,
            "a first-run command is a symbolic link".into(),
        );
    }
    scratch(tree, steps, Duration::from_secs(limit)).unwrap_or_else(|_| {
        (
            "error",
            0,
            "the scratch copy could not be read or written".into(),
        )
    })
}
