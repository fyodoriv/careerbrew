//! Local privacy scan launcher. No Cargo dependencies on the warm path.
use std::env;
use std::fs;
use std::io::{self, Error};
use std::path::{Path, PathBuf};
use std::process::Command;

fn output(command: &mut Command) -> io::Result<String> {
    let result = command.output()?;
    if !result.status.success() {
        return Err(Error::other("cannot verify scanner inputs"));
    }
    Ok(String::from_utf8_lossy(&result.stdout)
        .trim_end()
        .to_owned())
}

fn key() -> io::Result<String> {
    output(Command::new("bash").args(["scripts/build-native.sh", "--scan-key"]))
}

fn stamp(path: &Path, key: &str) -> io::Result<String> {
    let hash = output(
        Command::new("shasum")
            .args(["-a", "256"])
            .stdin(fs::File::open(path)?),
    )?;
    Ok(format!("{key} {hash}\n"))
}

fn primary() -> Option<PathBuf> {
    let list = output(Command::new("git").args(["worktree", "list", "--porcelain", "-z"])).ok()?;
    let root = list.split('\0').next()?.strip_prefix("worktree ")?;
    Some(Path::new(root).join("target/release/careerbrew-native"))
}

// Pin the checked inode until exec, even if another build replaces the original.
fn run(program: &Path, expected: &str, cache: &Path) -> io::Result<()> {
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
        let status = Command::new(&pinned)
            .args(env::args_os().skip(2))
            .status()?;
        Ok(status.code().unwrap_or(1))
    })();
    let _ = fs::remove_file(pinned);
    std::process::exit(result?);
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

fn main() -> io::Result<()> {
    let cache = PathBuf::from(env::args_os().nth(1).unwrap());
    remove_abandoned(&cache)?;
    let before = key()?;
    if let Some(program) = primary() {
        let _ = run(&program, &before, &cache);
    }
    let program = cache.join(format!("{before}.bin"));
    let _ = run(&program, &before, &cache);

    // Serialize publication and eviction across worktrees, then recheck.
    let lock = fs::File::create(cache.join("build.lock"))?;
    lock.lock()?;
    if key()? != before {
        return Err(Error::other("scanner inputs changed while waiting"));
    }
    let _ = run(&program, &before, &cache);
    eprintln!("native.sh: building careerbrew-native for privacy scan");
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
    let built = Path::new("target/debug/careerbrew-native");
    // A cross-target build must never republish an old host executable.
    let previous = fs::metadata(built).and_then(|m| m.modified()).ok();
    let status = Command::new("cargo")
        .args([
            "build",
            "--quiet",
            "--locked",
            "--target-dir",
            "target",
            "-p",
            "careerbrew-cli",
            "--bin",
            "careerbrew-native",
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
    drop(lock);
    run(&program, &before, &cache)
}
