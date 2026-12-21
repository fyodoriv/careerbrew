//! Select local Python tests from tracked, staged and new public paths.
mod references;
mod runner;

use careerbrew_xtask::python_source::{read, regular};
use references::References;
use std::{
    collections::{BTreeMap, BTreeSet},
    env, io,
    path::{Path, PathBuf},
    process::{Command, ExitCode, Stdio},
};

type Paths = BTreeSet<String>;

fn git(root: &Path, args: &[&str]) -> io::Result<String> {
    let mut cmd = Command::new("git");
    for (key, _) in env::vars_os() {
        if key.as_encoded_bytes().starts_with(b"GIT_") {
            cmd.env_remove(key);
        }
    }
    let out = cmd
        .current_dir(root)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(Stdio::null())
        .args(["-c", "core.fsmonitor=false"])
        .args(args)
        .output()?;
    if !out.status.success() {
        return Err(io::Error::other("git failed"));
    }
    String::from_utf8(out.stdout).map_err(io::Error::other)
}

fn paths(root: &Path, args: &[&str]) -> io::Result<Paths> {
    let out = git(root, args)?;
    if !out.is_empty() && !out.ends_with('\0') {
        return Err(io::Error::other("invalid git paths"));
    }
    Ok(out.split_terminator('\0').map(str::to_owned).collect())
}

fn changed(root: &Path, reference: Option<&str>) -> io::Result<Paths> {
    let diff = |extra: &[&str]| {
        let mut args = vec![
            "diff",
            "--name-only",
            "-z",
            "--no-renames",
            "--no-ext-diff",
            "--no-textconv",
        ];
        args.extend_from_slice(extra);
        args.push("--");
        paths(root, &args)
    };
    let mut edits = diff(&["--cached"])?;
    edits.extend(diff(&[])?);
    edits.extend(paths(
        root,
        &["ls-files", "-z", "--others", "--exclude-standard"],
    )?);
    if let Some(reference) = reference {
        let hash = git(
            root,
            &[
                "rev-parse",
                "--verify",
                "--end-of-options",
                &format!("{reference}^{{commit}}"),
            ],
        )?;
        edits.extend(diff(&[hash.trim(), "HEAD"])?);
    }
    Ok(edits)
}

fn is_test(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or_default();
    path.starts_with("tests/") && name.starts_with("test_") && name.ends_with(".py")
}

fn select(root: &Path, edits: Paths) -> io::Result<Paths> {
    if edits.is_empty() {
        return Ok(Paths::new());
    }
    let listed = paths(
        root,
        &[
            "ls-files",
            "-z",
            "--cached",
            "--others",
            "--exclude-standard",
            "--",
            "tests",
            "scripts",
        ],
    )?;
    let mut modules = Paths::new();
    let mut unsafe_test = false;
    let mut scripts = Paths::new();
    for path in listed {
        if is_test(&path) {
            if regular(root, &path).is_ok() {
                modules.insert(path);
            } else {
                unsafe_test = true;
            }
        } else if path.starts_with("scripts/") && (path.ends_with(".py") || path.ends_with(".sh")) {
            scripts.insert(path);
        }
    }
    let mut selected = &edits & &modules;
    let remaining = &edits - &modules;
    if remaining.is_empty() {
        return Ok(selected);
    }
    if unsafe_test || remaining.iter().any(|p| p.starts_with("tests/")) {
        return Ok(modules);
    }
    for path in &remaining {
        if let Err(error) = regular(root, path) {
            if error.kind() != io::ErrorKind::NotFound {
                return Ok(modules);
            }
        }
    }
    let mut lookup = BTreeMap::new();
    for path in modules.iter().chain(&scripts) {
        let Ok(refs) = read(root, path).and_then(|text| References::parse(path, &text)) else {
            return Ok(modules);
        };
        lookup.insert(path, refs);
    }
    // Follow scripts transitively. One unknown non-document change selects
    // every safe test, even if other changes have known readers.
    for path in &remaining {
        let mut dependencies = BTreeSet::from([path]);
        let mut pending = vec![path];
        while let Some(dep) = pending.pop() {
            for script in &scripts {
                if !dependencies.contains(script) && lookup[script].mentions(dep) {
                    dependencies.insert(script);
                    pending.push(script);
                }
            }
        }
        let mut covered = false;
        for test in &modules {
            if dependencies.iter().any(|dep| lookup[test].mentions(dep)) {
                selected.insert(test.clone());
                covered = true;
            }
        }
        if !covered
            && !Path::new(path)
                .extension()
                .and_then(|s| s.to_str())
                .is_some_and(|s| s.eq_ignore_ascii_case("md") || s.eq_ignore_ascii_case("markdown"))
        {
            return Ok(modules);
        }
    }
    Ok(selected)
}

fn selection(reference: Option<&str>) -> io::Result<(PathBuf, Paths)> {
    let name = git(&env::current_dir()?, &["rev-parse", "--show-toplevel"])?;
    let root = Path::new(name.strip_suffix('\n').unwrap_or(&name)).canonicalize()?;
    let modules = select(&root, changed(&root, reference)?)?;
    Ok((root, modules))
}

const USAGE:&str="usage: tests-affected [--run] [ref]\nList affected Python test modules. Use --run only in a trusted checkout and Python environment.";

fn main() -> ExitCode {
    let (mut run, mut positional, mut reference) = (false, false, None);
    for arg in env::args().skip(1) {
        match arg.as_str() {
            "--" if !positional => positional = true,
            "--run" if !positional => run = true,
            "--help" | "-h" if !positional => {
                println!("{USAGE}");
                return ExitCode::SUCCESS;
            }
            _ if reference.is_none() && (positional || !arg.starts_with('-') || arg == "-") => {
                reference = Some(arg)
            }
            _ => {
                eprintln!("{USAGE}");
                return 2.into();
            }
        }
    }
    let Ok((root, modules)) = selection(reference.as_deref()) else {
        eprintln!("tests_affected: could not read repository changes or resolve the requested ref");
        return 2.into();
    };
    if run {
        match runner::run(&root, modules) {
            Ok(code) => code.into(),
            Err(_) => {
                eprintln!("tests_affected: could not start or clean up selected test processes");
                2.into()
            }
        }
    } else {
        for path in modules {
            println!("{path}");
        }
        ExitCode::SUCCESS
    }
}
