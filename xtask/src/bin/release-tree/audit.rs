//! Count-only machine findings. A complete inventory still needs a signed review.
#[path = "guards.rs"]
pub(super) mod guards;
#[path = "identity.rs"]
pub(super) mod identity;
#[path = "words.rs"]
pub(super) mod words;

use super::{binary, dangling, media, opaque_media, Result, Tree};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    env, fs,
    io::{self, BufReader, Write},
    os::unix::fs::PermissionsExt,
    process::{Command, ExitCode, Stdio},
    time::Duration,
};
use wait_timeout::ChildExt;

pub(super) type Finding = (&'static str, usize, String);

#[path = "reviews.rs"]
pub(super) mod reviews;

pub(super) fn counted(hits: usize) -> Finding {
    (if hits == 0 { "pass" } else { "fail" }, hits, String::new())
}

pub(super) fn inventory(tree: &Tree) -> Finding {
    const DIR: &str = "docs/proof/public-readiness-binaries.d/";
    let mut malformed = usize::from(
        tree.files
            .contains_key("docs/proof/public-readiness-binaries.tsv"),
    );
    let mut rows = BTreeMap::new();
    for (name, file) in &tree.files {
        let Some(key) = name.strip_prefix(DIR).and_then(|s| s.strip_suffix(".tsv")) else {
            continue;
        };
        let text = String::from_utf8_lossy(&file.bytes);
        let cells = text
            .strip_suffix('\n')
            .filter(|s| !s.contains('\n'))
            .map(|s| s.split('\t').map(str::to_owned).collect::<Vec<_>>())
            .unwrap_or_default();
        if cells.len() == 3 {
            rows.insert(key, cells);
        } else {
            malformed += 1;
        }
    }
    let (mut pending, mut missing, mut changed, mut metadata, mut unverified) = (0, 0, 0, 0, 0);
    for (path, file) in &tree.files {
        let data = &file.bytes;
        if file.mode == "120000" || !binary(path, data) {
            continue;
        }
        let Some(cells) = rows.remove(path.as_str()) else {
            missing += 1;
            continue;
        };
        let (source, digest, generator) = (cells[0].as_str(), &cells[1], &cells[2]);
        let reviewed = matches!(source, "own-recording" | "third-party-licensed");
        let verified_source = match source {
            "generated" => tree.files.contains_key(generator),
            "synthetic" | "own-recording" | "third-party-licensed" => generator == "-",
            _ => false,
        };
        if source == "pending" {
            pending += 1;
        } else if !verified_source {
            missing += 1;
        } else if digest != &format!("{:x}", Sha256::digest(data)) {
            changed += 1;
        } else if !opaque_media(path, data)
            && (media::named(path) || data.starts_with(media::PNG) || data.starts_with(b"RIFF"))
        {
            metadata += usize::from(!media::valid(data));
        } else if !reviewed {
            unverified += 1;
        }
    }
    let stale = rows.len();
    let count = missing + pending + changed + metadata + unverified + stale + malformed;
    if count == 0 {
        (
            "unsigned",
            0,
            "inventory complete, review not signed".into(),
        )
    } else {
        let note = format!("inventory: missing={missing} pending={pending} changed={changed} metadata={metadata} unverified={unverified} stale={stale} malformed={malformed}");
        ("fail", count, note)
    }
}

fn scan(tree: &Tree) -> Result<usize> {
    let tmp = tempfile::tempdir()?;
    let export = tmp.path().join("tree");
    let empty = tmp.path().join("empty");
    let report = tmp.path().join("report.json");
    fs::create_dir(&empty)?;
    for (path, file) in &tree.files {
        // Scan the link text as a regular blob. Never follow a release link.
        let target = export.join(path);
        fs::create_dir_all(target.parent().unwrap())?;
        fs::File::create_new(target)?.write_all(&file.bytes)?;
    }
    let mut child = Command::new("gitleaks")
        .args([
            "detect",
            "--no-git",
            "--no-banner",
            "--redact",
            "--exit-code",
            "0",
            "--source",
        ])
        .arg(export)
        .args(["--ignore-gitleaks-allow", "--gitleaks-ignore-path"])
        .arg(empty)
        .args(["--report-format", "json", "--report-path"])
        .arg(&report)
        .env_remove("GITLEAKS_CONFIG")
        .env_remove("GITLEAKS_CONFIG_TOML")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .stdout(Stdio::null())
        .spawn()?;
    match child.wait_timeout(Duration::from_secs(300)) {
        Ok(Some(status)) if status.success() => {}
        _ => {
            let _ = child.kill();
            let _ = child.wait();
            return Err(io::Error::other("scanner failed"));
        }
    }
    let hits: Vec<serde::de::IgnoredAny> =
        serde_json::from_reader(BufReader::new(fs::File::open(report)?))?;
    Ok(hits.len())
}

pub(super) fn secrets(tree: &Tree) -> Finding {
    let hidden = tree
        .files
        .keys()
        .filter(|path| {
            matches!(
                path.rsplit('/').next(),
                Some(".gitleaks.toml" | ".gitleaksignore")
            )
        })
        .count();
    if hidden > 0 {
        return (
            "error",
            hidden,
            "the tree holds a gitleaks config or ignore file".into(),
        );
    }
    if !env::split_paths(&env::var_os("PATH").unwrap_or_default()).any(|folder| {
        folder
            .join("gitleaks")
            .metadata()
            .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    }) {
        return ("error", 0, "gitleaks is not installed".into());
    }
    match scan(tree) {
        Ok(count) => counted(count),
        Err(_) => ("error", 0, "gitleaks did not finish".into()),
    }
}

pub(super) fn links(tree: &Tree, project: &toml::Table) -> Result<Finding> {
    let Some(name) = project
        .get("name")
        .and_then(|name| name.as_str())
        .filter(|s| !s.is_empty())
    else {
        let note = format!("no project name in {}", project_home(tree));
        return Ok(("error", 0, note));
    };
    let link = regex::bytes::Regex::new(&format!(r"{}/(pull|issues)/[0-9]+", regex::escape(name)))
        .map_err(|_| io::Error::other("project name too large"))?;
    Ok(counted(
        tree.files
            .values()
            .filter(|f| !f.bytes.contains(&0) && link.is_match(&f.bytes))
            .count(),
    ))
}

fn manifest(tree: &Tree, path: &str) -> Option<String> {
    let file = tree.files.get(path)?;
    Some(String::from_utf8_lossy(&file.bytes).into_owned())
}

/// The file that holds the project values of this tree.
pub(super) fn project_home(tree: &Tree) -> &'static str {
    careerbrew_xtask::project::home(|path| manifest(tree, path))
}

pub(super) fn project_table(tree: &Tree) -> toml::Table {
    careerbrew_xtask::project::table(|path| manifest(tree, path))
}

pub fn owner_words(tree: &Tree, allow_override: bool) -> Result<ExitCode> {
    let project = project_table(tree);
    let name = project.get("name").and_then(|n| n.as_str());
    words::run(tree, name.unwrap_or_default(), allow_override)
}

pub fn run(tree: &Tree, owner_guards: bool) -> Result<ExitCode> {
    let project = &project_table(tree);
    if owner_guards {
        return guards::run(tree, project);
    }
    let results = [
        ("S3", identity::check(tree, project, false)),
        ("S7", inventory(tree)),
        ("S11", secrets(tree)),
        ("S13", links(tree, project)?),
        ("S21", counted(dangling(tree)?.len())),
    ];
    let failed = results
        .iter()
        .any(|(_, (state, _, _))| matches!(*state, "fail" | "error"));
    println!("{}", serde_json::to_string(&BTreeMap::from(results))?);
    Ok(ExitCode::from(u8::from(failed)))
}
