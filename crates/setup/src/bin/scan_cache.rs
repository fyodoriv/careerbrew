//! Local privacy scan launcher. No Cargo invocation on the warm path.
//! It builds and saves `careerbrew-scan` (`crates/setup`), which answers only
//! a scan that finishes; `careerbrew-native` answers the rest (#3179), and
//! only this checkout's: the saved key does not cover its command line.
use sha2::{Digest, Sha256};
use std::env;
use std::fs;
use std::io::{self, Error};
use std::path::{Path, PathBuf};
use std::process::Command;

fn output(command: &mut Command) -> io::Result<String> {
    let result = command.output()?;
    if !result.status.success() {
        eprint!("{}", String::from_utf8_lossy(&result.stderr));
        return Err(Error::other("cannot verify scanner inputs"));
    }
    Ok(String::from_utf8_lossy(&result.stdout)
        .trim_end()
        .to_owned())
}

/// `careerbrew-scan` exits with this before it prints: run the whole program.
const FULL: i32 = 75;

fn key() -> io::Result<String> {
    output(Command::new("bash").args(["scripts/build-native.sh", "--scan-key"]))
}

fn stamp(path: &Path, key: &str) -> io::Result<String> {
    let mut hash = Sha256::new();
    io::copy(&mut fs::File::open(path)?, &mut hash)?;
    // Preserve the stdin checksum format of existing scanner stamps.
    Ok(format!("{key} {:x}  -\n", hash.finalize()))
}

// Pin the checked inode until exec, even if another build replaces the original.
// `lock` is released before the scan, so that waiting scans do not queue
// behind it.
fn run(
    program: &Path,
    expected: &str,
    cache: &Path,
    lock: &mut Option<fs::File>,
) -> io::Result<()> {
    let saved = fs::read_to_string(program.with_extension("scan"))?;
    if !saved.starts_with(expected) || !program.symlink_metadata()?.is_file() {
        return Err(Error::other("different scanner"));
    }
    let pinned = cache.join(format!(".run-{}", std::process::id()));
    fs::hard_link(program, &pinned)?;
    let result: io::Result<i32> = (|| {
        if stamp(&pinned, expected)? != saved
            || !Command::new(&pinned)
                .arg("--version")
                .output()?
                .status
                .success()
        {
            return Err(Error::other("invalid scanner"));
        }
        if key()? != expected {
            return Err(Error::other("scanner inputs changed during verification"));
        }
        drop(lock.take());
        let status = Command::new(&pinned)
            .args(env::args_os().skip(2))
            .status()?;
        Ok(status.code().unwrap_or(1))
    })();
    let _ = fs::remove_file(pinned);
    match result? {
        FULL => full_program(),
        code => std::process::exit(code),
    }
}

/// The scan did not finish, so `careerbrew-native` runs it and prints why.
fn full_program() -> ! {
    let Ok(host) = host_target() else {
        std::process::exit(1);
    };
    let status = Command::new("cargo")
        .args(["run", "--quiet", "--locked", "--target-dir", "target"])
        .args(["--target", &host])
        .args(["-p", "careerbrew-cli", "--bin", "careerbrew-native", "--"])
        .args(env::args_os().skip(2))
        .status();
    std::process::exit(status.ok().and_then(|s| s.code()).unwrap_or(1));
}

// Interrupted launches can leave hard links and partial copies outside
// the three saved programs. Other worktrees may still be using theirs.
fn remove_abandoned(cache: &Path) -> io::Result<()> {
    for entry in fs::read_dir(cache)? {
        let entry = entry?;
        let name = entry.file_name();
        let name = name.to_string_lossy();
        let Some(pid) = name
            .strip_prefix(".run-")
            .or_else(|| name.strip_prefix(".build-"))
        else {
            continue;
        };
        if pid.parse::<u32>().is_ok_and(|id| id > 0)
            && Command::new("kill")
                .args(["-0", pid])
                .output()?
                .status
                .code()
                == Some(1)
        {
            let _ = fs::remove_file(entry.path());
        }
    }
    Ok(())
}

fn host_target() -> io::Result<String> {
    output(Command::new("rustc").arg("-vV"))?
        .lines()
        .find_map(|line| line.strip_prefix("host: "))
        .filter(|host| !host.is_empty())
        .map(String::from)
        .ok_or_else(|| Error::other("cannot determine scanner host"))
}

fn main() -> io::Result<()> {
    let cache = PathBuf::from(env::args_os().nth(1).unwrap());
    remove_abandoned(&cache)?;
    let before = key()?;
    let program = cache.join(format!("{before}.bin"));
    let _ = run(&program, &before, &cache, &mut None);

    // Serialize publication and eviction across worktrees, then recheck.
    let lock = fs::File::create(cache.join("build.lock"))?;
    lock.lock()?;
    let mut lock = Some(lock);
    if key()? != before {
        return Err(Error::other("scanner inputs changed while waiting"));
    }
    let _ = run(&program, &before, &cache, &mut lock);
    if lock.is_none() {
        return Err(Error::other("the saved scanner did not run"));
    }
    eprintln!("native.sh: building careerbrew-scan for privacy scan");
    // As in build-native.sh, defeat Cargo's mtime shortcut on changed inputs.
    for entry in fs::read_dir("crates")? {
        let root = entry?.path();
        for file in ["src/lib.rs", "src/main.rs", "build.rs"] {
            let path = root.join(file);
            if path.is_file() {
                fs::File::open(path)?.set_modified(std::time::SystemTime::now())?;
            }
        }
    }
    let host = host_target()?;
    let built = Path::new("target")
        .join(&host)
        .join("debug/careerbrew-scan");
    // A cross-target build must never republish an old host executable.
    let previous = fs::metadata(&built).and_then(|m| m.modified()).ok();
    let status = Command::new("cargo")
        .args([
            "build",
            "--quiet",
            "--locked",
            "--target-dir",
            "target",
            "--target",
            &host,
            "-p",
            "careerbrew-setup",
            "--bin",
            "careerbrew-scan",
        ])
        .status()?;
    if !status.success() || previous == Some(built.metadata()?.modified()?) || key()? != before {
        return Err(Error::other("scanner build failed or inputs changed"));
    }
    let temp = cache.join(format!(".build-{}", std::process::id()));
    fs::copy(built, &temp)?;
    let proof = stamp(&temp, &before)?;
    fs::rename(&temp, &program)?;
    fs::write(program.with_extension("scan"), proof)?;
    let mut saved = Vec::new();
    for entry in fs::read_dir(&cache)? {
        let path = entry?.path();
        if path.extension().is_some_and(|ext| ext == "bin") {
            saved.push((path.metadata()?.modified()?, path));
        }
    }
    saved.sort();
    for (_, old) in saved.iter().rev().skip(3) {
        fs::remove_file(old)?;
        let _ = fs::remove_file(old.with_extension("scan"));
    }
    run(&program, &before, &cache, &mut lock)
}
