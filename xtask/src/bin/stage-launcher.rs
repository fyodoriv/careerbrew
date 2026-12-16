//! Stage only in an explicit directory. No default launcher or CLI until rust-26.
use std::{
    env, fs,
    io::{self, Write},
    os::unix::fs::PermissionsExt,
    path::Path,
};
use tempfile::NamedTempFile;

const MARKER: &str = "# careerbrew launcher, written by scripts/install-launcher.sh";

fn quoted(path: &Path) -> io::Result<String> {
    let s = path
        .to_str()
        .ok_or_else(|| io::Error::other("path must be UTF-8"))?;
    Ok(format!("'{}'", s.replace('\'', "'\\''")))
}

fn stage(root: &Path, bin: &Path, cli: &Path) -> io::Result<()> {
    let root = root.canonicalize()?;
    if !root.is_dir() || !bin.is_absolute() || !cli.is_absolute() {
        return Err(io::Error::other(
            "supply a checkout, absolute bin directory and absolute executable",
        ));
    }
    if root.join(".git").is_file() && env::var("CAREERBREW_LAUNCHER_FORCE").as_deref() != Ok("1") {
        println!(
            "skipped: {} is a linked worktree; the launcher stays on the main checkout",
            root.display()
        );
        return Ok(());
    }
    let launcher = bin.join("careerbrew");
    let existing = match launcher.symlink_metadata() {
        Ok(meta)
            if meta.is_file()
                && fs::read_to_string(&launcher)
                    .is_ok_and(|s| s.lines().nth(1) == Some(MARKER)) =>
        {
            true
        }
        Ok(_) => {
            println!(
                "kept: {} is not careerbrew's launcher; remove it and rerun to install",
                launcher.display()
            );
            return Ok(());
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => false,
        Err(e) => return Err(e),
    };
    let cli = cli.canonicalize()?;
    let meta = cli.metadata()?;
    if !meta.is_file()
        || meta.permissions().mode() & 0o111 == 0
        || launcher.canonicalize().is_ok_and(|p| p == cli)
    {
        return Err(io::Error::other("expected a separate executable CLI"));
    }
    fs::create_dir_all(bin)?;
    let mut tmp = NamedTempFile::new_in(bin)?;
    writeln!(tmp, "#!/bin/sh\n{MARKER}\nroot={}", quoted(&root)?)?;
    writeln!(
        tmp,
        r#"if [ "${{1:-}}" = where ]; then printf '%s\n' "$root"; exit 0; fi"#
    )?;
    writeln!(tmp, "exec {} \"$@\"", quoted(&cli)?)?;
    tmp.as_file()
        .set_permissions(fs::Permissions::from_mode(0o755))?;
    if existing {
        tmp.persist(&launcher)?;
    } else {
        tmp.persist_noclobber(&launcher)?;
    }
    println!("installed: {} -> {}", launcher.display(), root.display());
    if !env::split_paths(&env::var_os("PATH").unwrap_or_default()).any(|p| p == bin) {
        println!(
            "note: add {} to PATH so agents and shells find \x60careerbrew\x60",
            bin.display()
        );
    }
    Ok(())
}

fn main() -> io::Result<()> {
    let args = env::args_os().skip(1).collect::<Vec<_>>();
    let [checkout, bin, cli] = args.as_slice() else {
        return Err(io::Error::other(
            "usage: stage-launcher CHECKOUT BIN_DIR CLI",
        ));
    };
    stage(Path::new(checkout), Path::new(bin), Path::new(cli))
}
