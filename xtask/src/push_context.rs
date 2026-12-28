//! Verify bounded pre-push records. Never print remote names, URLs or input records.
use std::{
    collections::HashSet,
    env,
    ffi::OsStr,
    io::{self, IsTerminal, Read, Seek},
    os::unix::ffi::OsStrExt,
    process::{Child, Command, ExitCode, ExitStatus, Stdio},
    time::Duration,
};
use wait_timeout::ChildExt;

const ROOT: &str = "22e3e591b70dd8a5f8a1111355201b85c8f68ed5";
const LIMIT: u64 = 1024 * 1024;
const INVALID: &str = "pre-push context invalid or unavailable; retry through Git";

pub(crate) fn wait(mut child: Child, seconds: u64) -> io::Result<ExitStatus> {
    match child.wait_timeout(Duration::from_secs(seconds)) {
        Ok(Some(status)) => Ok(status),
        result => {
            let _ = child.kill();
            let _ = child.wait();
            Err(result
                .err()
                .unwrap_or_else(|| io::ErrorKind::TimedOut.into()))
        }
    }
}

fn git(args: &[&OsStr]) -> Option<(bool, String)> {
    let mut buf = tempfile::tempfile().ok()?;
    let child = Command::new("git")
        .args(args)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .stdout(buf.try_clone().ok()?)
        .spawn()
        .ok()?;
    let status = wait(child, 30).ok()?;
    buf.rewind().ok()?;
    let mut out = String::new();
    buf.read_to_string(&mut out).ok()?;
    Some((status.success(), out))
}
fn object(id: &str) -> Option<bool> {
    Some(git(&["cat-file".as_ref(), "-e".as_ref(), id.as_ref()])?.0)
}
fn hex(s: &[u8]) -> bool {
    s.iter()
        .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}
fn zero(s: &str) -> bool {
    s.bytes().all(|b| b == b'0')
}

struct Push<'a> {
    refs: Vec<(&'a str, &'a str)>,
    remote: Option<&'a str>,
}

fn parse(data: &[u8]) -> Option<Push<'_>> {
    if data.len() > LIMIT as usize {
        return None;
    }
    let mut fields = data.split(|b| *b == 0);
    let (name, url, payload) = (fields.next()?, fields.next()?, fields.next()?);
    if fields.next().is_some()
        || [name, url]
            .iter()
            .any(|s| s.is_empty() || s.iter().any(u8::is_ascii_control))
    {
        return None;
    }
    let (true, fmt) = git(&["rev-parse".as_ref(), "--show-object-format".as_ref()])? else {
        return None;
    };
    let width = match fmt.as_str() {
        "sha1\n" => 40,
        "sha256\n" => 64,
        _ => return None,
    };
    let remote = std::str::from_utf8(name).ok().filter(|s| {
        s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
    });
    let mut refs = Vec::new();
    let mut seen = HashSet::new();
    if !payload.is_empty() {
        if !payload.ends_with(b"\n") || payload.iter().filter(|b| **b == b'\n').count() > 1000 {
            return None;
        }
        for row in payload[..payload.len() - 1].split(|b| *b == b'\n') {
            let mut parts = row.split(|b| *b == b' ');
            let (src, new, dest, old) =
                (parts.next()?, parts.next()?, parts.next()?, parts.next()?);
            if parts.next().is_some()
                || [new, old].iter().any(|id| id.len() != width || !hex(id))
                || !dest.starts_with(b"refs/")
                || !seen.insert(dest)
                || !git(&["check-ref-format".as_ref(), OsStr::from_bytes(dest)])?.0
            {
                return None;
            }
            let (new, old) = (
                std::str::from_utf8(new).ok()?,
                std::str::from_utf8(old).ok()?,
            );
            if zero(new) {
                if src != b"(delete)" || zero(old) {
                    return None;
                }
            } else if src.is_empty()
                || src.len() > 1024
                || src == b"(delete)"
                || src.iter().any(u8::is_ascii_control)
            {
                return None;
            }
            refs.push((new, old));
        }
    }
    Some(Push { refs, remote })
}

impl Push<'_> {
    fn histories(&self) -> Option<usize> {
        let root = env::var("CAREERBREW_PUBLIC_ROOT")
            .ok()
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| ROOT.into());
        if !(40..=64).contains(&root.len()) || !hex(root.as_bytes()) {
            return None;
        }
        let mut bad = 0;
        for &(new, _) in &self.refs {
            if zero(new) || !object(new)? {
                continue;
            }
            if !object(&format!("{new}^{{commit}}"))? {
                bad += 1;
                continue;
            }
            let (ok, roots) = git(&[
                "rev-list".as_ref(),
                "--max-parents=0".as_ref(),
                new.as_ref(),
            ])?;
            if !ok || !roots.split_whitespace().eq([root.as_str()]) {
                bad += 1
            }
        }
        Some(bad)
    }
    fn tips(&self) -> String {
        if self.remote != Some("origin") {
            return "unpublished-remote".into();
        }
        let new: Vec<&str> = self.refs.iter().map(|&(new, _)| new).collect();
        new.into_iter()
            .filter(|new| !zero(new))
            .collect::<Vec<_>>()
            .join(" ")
    }
    fn ranges(&self) -> Option<Vec<String>> {
        let mut ranges = Vec::new();
        for &(new, old) in &self.refs {
            if zero(new) || !object(new)? {
                continue;
            }
            ranges.push(if !zero(old) && object(&format!("{old}^{{commit}}"))? {
                format!("{old}..{new}")
            } else if let Some(remote) = self.remote {
                format!("{new} --not --remotes={remote}")
            } else {
                new.into()
            });
        }
        Some(ranges)
    }
}

fn scan(range: &str) -> Result<(), &'static str> {
    let mut args = vec![OsStr::new("rev-list"), OsStr::new("--quiet")];
    args.extend(range.split(' ').map(OsStr::new));
    if !git(&args).ok_or(INVALID)?.0 {
        return Err("pre-push secret scan unavailable: Git cannot read a pushed range; repair the repository");
    }
    let result = Command::new("gitleaks")
        .args([
            "git",
            "--no-banner",
            "--redact",
            "-l",
            "warn",
            &format!("--log-opts=-m {range}"),
        ])
        .stdin(Stdio::null())
        .spawn()
        .and_then(|c| wait(c, 300));
    match result{
        Ok(status) if status.success()=>Ok(()),
        Ok(_)=>Err("pre-push: gitleaks found a secret in a pushed commit, or could not scan it. Remove the commit from the branch; never push it"),
        Err(e) if e.kind()==io::ErrorKind::NotFound=>Err("gitleaks missing (fix - brew install gitleaks)"),
        Err(_)=>Err("pre-push secret scan unavailable; repair the repository setup")
    }
}

fn verify(
    announce: impl FnOnce(String),
    privacy: impl FnOnce() -> Result<ExitCode, &'static str>,
) -> Result<ExitCode, &'static str> {
    let mut data = Vec::new();
    io::stdin()
        .take(LIMIT + 1)
        .read_to_end(&mut data)
        .map_err(|_| INVALID)?;
    let push = parse(&data).ok_or(INVALID)?;
    let bad = push.histories().ok_or(INVALID)?;
    if bad > 0 {
        eprintln!("pre-push: {bad} pushed ref(s) do not descend from the public first commit. This checkout holds the history from before the public release (or is a shallow clone). Do not push it. Fix: follow docs/migrate-to-public-history.md");
        return Ok(ExitCode::FAILURE);
    }
    announce(format!(
        "pre-push context: {} ref record(s) checked; target not verified",
        push.refs.len()
    ));
    // The privacy scan warns only for files that no pushed commit changes, so it
    // needs the pushed commits. Only `origin` is known to hold `origin/main`.
    env::set_var("CAREERBREW_PUSH_TIPS", push.tips());
    let status = privacy()?;
    if status != ExitCode::SUCCESS {
        return Ok(status);
    }
    for range in push.ranges().ok_or(INVALID)? {
        scan(&range)?;
    }
    Ok(ExitCode::SUCCESS)
}

pub(crate) fn command(privacy: impl FnOnce() -> Result<ExitCode, &'static str>) -> ExitCode {
    // The reference validator buffers its summary until its child scans
    // finish when Git pipes stdout. Preserve the order on both kinds of output.
    let buffered = !io::stdout().is_terminal()
        && std::env::var_os("PYTHONUNBUFFERED").is_none_or(|v| v.is_empty() || v == "0");
    let mut summary = None;
    let status = verify(
        |line| {
            if buffered {
                summary = Some(line);
            } else {
                println!("{line}");
            }
        },
        privacy,
    )
    .unwrap_or_else(|message| {
        eprintln!("{message}");
        ExitCode::FAILURE
    });
    if let Some(line) = summary {
        println!("{line}");
    }
    status
}
