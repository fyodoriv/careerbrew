//! Explicit owner checks. Keep tool contents and scanner output inside this invocation.
use super::{identity, Finding, Result, Tree};
use regex::Regex;
use rustix::fs::{access, Access};
use std::{
    collections::BTreeMap,
    env, fs,
    io::Read,
    path::{Path, PathBuf},
    process::{Command, ExitCode},
};

pub(super) fn executable(path: &Path) -> bool {
    path.is_file() && access(path, Access::EXEC_OK).is_ok()
}

pub(crate) fn scan(tree: &Tree) -> Result<Finding> {
    for flags in [&[][..], &["--cached"][..]] {
        let diff = Command::new("git")
            .arg("diff")
            .args(flags)
            .args(["--quiet", &tree.commit, "--"])
            .output()?;
        if !diff.status.success() {
            return Ok((
                "unmeasured",
                0,
                "the checkout or the index differs from the ref".into(),
            ));
        }
    }
    const SCAN: &str = "scripts/leak-check.sh";
    // Do not run an untracked script or a symlink in place of the reviewed tool.
    if !tree
        .files
        .get(SCAN)
        .is_some_and(|file| file.mode == "100755")
        || Path::new(SCAN).is_symlink()
        || !executable(Path::new(SCAN))
    {
        return Ok(("error", 0, "scripts/leak-check.sh is missing".into()));
    }
    let output = Command::new(SCAN).output()?;
    let summary =
        Regex::new(r"(?m)^privacy scan: ([0-9]+) file\(s\), ([0-9]+) finding\(s\)$").unwrap();
    let text = String::from_utf8_lossy(&output.stdout)
        .replace("\r\n", "\n")
        .replace('\r', "\n");
    let Some((files, hits)) = summary
        .captures(&text)
        .and_then(|m| Some((m[1].parse::<usize>().ok()?, m[2].parse::<usize>().ok()?)))
    else {
        return Ok(("error", 0, "the privacy scan printed no summary".into()));
    };
    Ok(if files == 0 {
        ("fail", hits, "the privacy scan read no file".into())
    } else if output.status.success() && hits == 0 {
        ("pass", 0, String::new())
    } else {
        ("fail", hits, String::new())
    })
}

fn marked(path: &Path, limit: u64, marker: &[u8]) -> bool {
    let mut bytes = Vec::new();
    executable(path)
        && fs::File::open(path)
            .and_then(|f| f.take(limit).read_to_end(&mut bytes))
            .is_ok()
        && bytes.windows(marker.len()).any(|part| part == marker)
}

fn hook_path() -> Result<PathBuf> {
    let config = Command::new("git")
        .args(["config", "--path", "--get", "core.hooksPath"])
        .output()?;
    let path = String::from_utf8_lossy(&config.stdout);
    let dir = match config.status.code() {
        Some(0) if !path.trim().is_empty() => PathBuf::from(path.trim()),
        Some(0 | 1) => {
            Path::new(super::super::git(&["rev-parse", "--git-common-dir"])?.trim()).join("hooks")
        }
        _ => return Err(std::io::Error::other("cannot read Git hook configuration")),
    };
    Ok(dir.join("pre-push"))
}

fn listed(gh: &Path, key: &str) -> Result<bool> {
    let list = env::var_os("DOTFILES_PUBLIC_PUSH_ALLOWLIST")
        .filter(|p| !p.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            Some(
                gh.canonicalize()
                    .ok()?
                    .parent()?
                    .join("../config/public-push-remotes.txt"),
            )
        });
    let Some(list) = list else {
        return Ok(false);
    };
    let text = match fs::read_to_string(list) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(e),
    };
    Ok(text.lines().any(|line| {
        let mut entry = line.split('#').next().unwrap_or_default().to_owned();
        entry.retain(|c| !c.is_whitespace());
        entry.to_lowercase() == key
    }))
}

pub(crate) fn publication(tree: &Tree, project: &toml::Table) -> Result<Finding> {
    let Ok((name, owners)) = identity::project_links(tree, project) else {
        return Ok((
            "error",
            0,
            "no link names the project's GitHub repository".into(),
        ));
    };
    let key = format!("github.com/{}/{name}", owners[0]).to_lowercase();
    let path = env::var_os("PATH").unwrap_or_else(|| "/bin:/usr/bin".into());
    let Some(gh) = env::split_paths(&path)
        .map(|dir| dir.join("gh"))
        .find(|p| executable(p))
    else {
        return Ok(("error", 0, "gh is not installed".into()));
    };
    let guarded = u8::from(marked(&gh, 200_000, b"gh_public_leak_guard"));
    let listed = u8::from(listed(&gh, &key)?);
    let marker = concat!("OSS_READINESS_", "INTERNAL_PATTERN");
    let hooked = u8::from(marked(&hook_path()?, 1_000_000, marker.as_bytes()));
    let gaps = usize::from(3 - guarded - listed - hooked);
    Ok((
        if gaps == 0 { "pass" } else { "fail" },
        gaps,
        format!("gh-guard={guarded} push-list={listed} pre-push-hook={hooked}"),
    ))
}

pub(super) fn run(tree: &Tree, project: &toml::Table) -> Result<ExitCode> {
    let findings = BTreeMap::from([("S2", scan(tree)?), ("S14", publication(tree, project)?)]);
    let failed = findings.values().any(|(status, _, _)| *status != "pass");
    println!("{}", serde_json::to_string(&findings)?);
    Ok(ExitCode::from(u8::from(failed)))
}
