//! Reject new paths that would disappear from the public release.
use crate::release_rules::{matches, parse, LIST};
use std::{
    io,
    process::{Command, ExitCode},
};

fn git(args: &[&str], failure: &str) -> io::Result<String> {
    let out = Command::new("git").args(args).output()?;
    if !out.status.success() {
        return Err(io::Error::other(failure.to_owned()));
    }
    String::from_utf8(out.stdout).map_err(io::Error::other)
}

fn excluded() -> io::Result<Vec<String>> {
    let base = git(
        &["merge-base", "HEAD", "refs/remotes/origin/main"],
        "cannot find the merge base of HEAD and origin/main.",
    )?;
    // A move into an excluded folder must count as an addition.
    let added = git(
        &[
            "diff",
            "--no-renames",
            "--name-only",
            "--diff-filter=A",
            "-z",
            base.trim(),
            "HEAD",
            "--",
        ],
        "cannot list added paths.",
    )?;
    let list = git(
        &["show", &format!("HEAD:{LIST}")],
        "cannot read the public release exclusion list.",
    )?;
    let (drop, keep) = parse(&list);
    Ok(added
        .split_terminator('\0')
        .filter(|path| matches(&drop, path) && !matches(&keep, path))
        .map(str::to_owned)
        .collect())
}

pub fn command() -> ExitCode {
    match excluded() {
        Ok(files) if files.is_empty() => {
            println!("check-release-additions: 0 new files excluded from the public release.");
            return ExitCode::SUCCESS;
        }
        Ok(files) => {
            for file in files {
                eprintln!("check-release-additions: the public release leaves out {file}. Put a proof or plan in docs/proof/.");
            }
        }
        Err(error) => eprintln!("check-release-additions: {error}"),
    }
    ExitCode::FAILURE
}
