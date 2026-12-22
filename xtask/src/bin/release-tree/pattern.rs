//! S1. A trusted caller supplies one expression over stdin. Keep it in this invocation.
use super::{error, Result, Tree};
use std::{
    io::{self, IsTerminal, Read, Write},
    os::{fd::AsRawFd, unix::process::CommandExt},
    process::{Command, ExitCode, Stdio},
};

const INVALID: &str = "the private pattern is not a valid expression";

pub(super) fn command(tool: &str) -> Command {
    let mut cmd = Command::new(tool);
    for key in [
        concat!("OSS_READINESS_", "INTERNAL_PATTERN"),
        "PUBLIC_READINESS_PATTERN",
        "PUBLIC_READINESS_PATTERN_FD",
        "PUBLIC_READINESS_PATTERN_FILE",
    ] {
        cmd.env_remove(key);
    }
    cmd
}

// Both grep implementations read the expression from a dedicated pipe.
// stdin remains available for the selected names or the commit message.
fn grep(pattern: &str, input: &[u8], tree: Option<&Tree>) -> Result<Vec<u8>> {
    let (reader, mut writer) = io::pipe()?;
    let fd = reader.as_raw_fd();
    let mut cmd = if tree.is_some() {
        let mut git = command("git");
        git.args(["grep", "-I", "-z"]);
        git
    } else {
        command("grep")
    };
    cmd.args(["-i", "-E", "-c", "-f", &format!("/dev/fd/{fd}")]);
    if let Some(tree) = tree {
        cmd.arg(&tree.commit);
    }
    // SAFETY: reader stays open until spawn returns. Only the child clears
    // close-on-exec on its read end. fcntl is async-signal-safe.
    unsafe {
        cmd.pre_exec(move || {
            if libc::fcntl(fd, libc::F_SETFD, 0) == -1 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        });
    }
    let mut child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    drop(reader);
    let sent = writeln!(writer, "{pattern}");
    drop(writer);
    let data = child.stdin.take().unwrap().write_all(input);
    let out = child.wait_with_output()?;
    sent?;
    data?;
    if !matches!(out.status.code(), Some(0 | 1)) {
        return Err(error(INVALID));
    }
    Ok(out.stdout)
}

fn count(pattern: &str, tree: &Tree) -> Result<usize> {
    let mut hits = 0usize;
    let files = grep(pattern, &[], Some(tree))?;
    let mut rest = std::str::from_utf8(&files).map_err(|_| error(INVALID))?;
    let prefix = format!("{}:", tree.commit);
    while !rest.is_empty() {
        let (name, tail) = rest.split_once('\0').ok_or_else(|| error(INVALID))?;
        let (number, more) = tail.split_once('\n').ok_or_else(|| error(INVALID))?;
        let name = name.strip_prefix(&prefix).ok_or_else(|| error(INVALID))?;
        if tree.files.contains_key(name) {
            hits += number.parse::<usize>().map_err(|_| error(INVALID))?;
        }
        rest = more;
    }
    let names = tree.order.join("\n");
    let message = command("git")
        .args(["log", "-1", "--format=%B", &tree.commit])
        .output()?;
    if !message.status.success() {
        return Err(error(INVALID));
    }
    for input in [names.as_bytes(), message.stdout.as_slice()] {
        let out = grep(pattern, input, None)?;
        hits += std::str::from_utf8(&out)
            .ok()
            .and_then(|s| s.trim().parse::<usize>().ok())
            .ok_or_else(|| error(INVALID))?;
    }
    Ok(hits)
}

pub(super) fn run(tree: &Tree) -> Result<ExitCode> {
    let mut input = String::new();
    if !io::stdin().is_terminal() {
        io::stdin()
            .read_to_string(&mut input)
            .map_err(|_| error("cannot read pattern"))?;
    }
    let pattern = input.trim();
    let result = if pattern.is_empty() {
        (
            "fail",
            0,
            "the private pattern file is missing or its pattern is empty",
        )
    } else if pattern.contains(['\n', '\0']) {
        ("error", 0, INVALID)
    } else {
        match count(pattern, tree) {
            Ok(0) => ("pass", 0, ""),
            Ok(hits) => ("fail", hits, ""),
            Err(_) => ("error", 0, INVALID),
        }
    };
    println!("{}", serde_json::json!({"S1":result}));
    Ok(ExitCode::from(u8::from(result.0 != "pass")))
}
