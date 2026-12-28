//! Run all public or owner readiness surfaces and print fixed, count-only rows.
#[path = "first_run.rs"]
mod first_run;
#[path = "identifiers.rs"]
mod identifiers;
#[path = "licences.rs"]
mod licences;

use super::{
    audit::{self, Finding},
    dangling, load_blobs, pattern, Result, Tree,
};
use regex::Regex;
use std::{collections::BTreeMap, process::ExitCode};

const ALLOW: &str = "config/public-readiness-allow.txt";
const BAD_ALLOW: &str = "an allow line is malformed or has no reason";
const SURFACES: &[(&str, &str, &str)] = &[
    ("S1", "machine", "private-reference pattern hits in text, names and commit message"),
    ("S2", "machine", "findings of the repo's own privacy scan"),
    ("S3", "machine", "files with owner identity outside the allowlist"),
    ("S4", "review", "other real people"),
    ("S5", "review", "personal facts by inference"),
    ("S6", "review", "work-derived stories"),
    ("S7", "review", "non-text files without a provenance line"),
    ("S8", "review", "fixtures and captured traffic"),
    ("S9", "review", "third-party content"),
    ("S10", "machine", "dependency licences"),
    ("S11", "machine", "gitleaks findings in the exported tree"),
    ("S12", "release-day", "git history"),
    ("S13", "release-day", "files that link to old pull request or issue numbers"),
    ("S14", "machine", "text the tools write to GitHub"),
    ("S15", "release-day", "copies outside the repository"),
    ("S16", "machine", "corporate plugin names"),
    ("S17", "machine", "first run for a stranger"),
    ("S18", "review", "the corporate-laptop story"),
    ("S19", "release-day", "settings of the new repository and the archive"),
    ("S20", "machine", "the owner's time zone, the zone's city (may not be the owner's city) and the country, in any file"),
    ("S21", "machine", "files that point to a path the release tree leaves out"),
    ("S22", "machine", "machine and account identifiers"),
];
const OWNER_ONLY: &[&str] = &["S1", "S2", "S14", "S16", "S20"];
const RELEASE_DAY: &[&str] = &["S12", "S15", "S19"];
const STATUSES: &[&str] = &[
    "pass",
    "fail",
    "error",
    "unmeasured",
    "unsigned",
    "owner-only",
    "release-day",
];

pub(super) fn allow_rules<'a>(tree: &'a Tree, id: &str) -> Option<Vec<(&'a str, &'a str)>> {
    let Some(file) = tree.files.get(ALLOW) else {
        return Some(vec![]);
    };
    let text = std::str::from_utf8(&file.bytes).ok()?;
    let start = Regex::new(r"^S\d+(?:\s|$)").unwrap();
    let pattern = Regex::new(r"^(S\d+) (\S+)(?: (.*))?$").unwrap();
    let mut rules = vec![];
    for line in careerbrew_policy::text::splitlines(text)
        .into_iter()
        .map(str::trim)
    {
        if !start.is_match(line) {
            continue;
        }
        let fields = pattern.captures(line)?;
        if line.contains("  ") || line.contains('\t') {
            return None;
        }
        if &fields[1] == id {
            let reason = fields.get(3)?.as_str();
            rules.push((fields.get(2)?.as_str(), reason));
        }
    }
    Some(rules)
}

fn findings(
    tree: &Tree,
    release: bool,
    first: bool,
    allow_override: bool,
) -> Result<BTreeMap<&'static str, Finding>> {
    let mut rows = BTreeMap::new();
    for &(id, _, _) in SURFACES {
        let row = if RELEASE_DAY.contains(&id) {
            ("release-day", 0, String::new())
        } else if !release && OWNER_ONLY.contains(&id) {
            ("owner-only", 0, "not run".into())
        } else {
            ("unmeasured", 0, "no check yet".into())
        };
        rows.insert(id, row);
    }
    if let Some((count, note)) = tree.problem {
        if release {
            rows.extend(audit::reviews::findings(tree, rows["S7"].clone()));
        }
        for id in [
            "S1", "S3", "S7", "S10", "S11", "S13", "S14", "S16", "S17", "S20", "S21", "S22",
        ] {
            if rows[id].0 != "owner-only" {
                rows.insert(id, ("error", count, note.into()));
            }
        }
        return Ok(rows);
    }
    if tree
        .files
        .get(careerbrew_xtask::project::ROOT)
        .and_then(|file| toml::from_str::<toml::Table>(&String::from_utf8_lossy(&file.bytes)).ok())
        .and_then(|parsed| {
            parsed
                .get("workspace")?
                .get("metadata")?
                .get("careerbrew")
                .cloned()
        })
        .is_some_and(|project| !project.is_table())
    {
        return Err(super::error("invalid project metadata"));
    }
    let project = audit::project_table(tree);
    rows.extend([
        ("S3", {
            let start = std::time::Instant::now();
            let result = audit::identity::check(tree, &project, release);
            eprintln!("S3 ms={}", start.elapsed().as_millis());
            result
        }),
        ("S7", {
            let start = std::time::Instant::now();
            let result = audit::inventory(tree);
            eprintln!("S7 ms={}", start.elapsed().as_millis());
            result
        }),
        ("S10", {
            let start = std::time::Instant::now();
            let result = licences::check(tree);
            eprintln!("S10 ms={}", start.elapsed().as_millis());
            result
        }),
        ("S11", {
            let start = std::time::Instant::now();
            let result = audit::secrets(tree);
            eprintln!("S11 ms={}", start.elapsed().as_millis());
            result
        }),
        ("S13", {
            let start = std::time::Instant::now();
            let result = audit::links(tree, &project)?;
            eprintln!("S13 ms={}", start.elapsed().as_millis());
            result
        }),
        ("S17", {
            let start = std::time::Instant::now();
            let result = first_run::check(tree, first);
            eprintln!("S17 ms={}", start.elapsed().as_millis());
            result
        }),
        ("S21", {
            let start = std::time::Instant::now();
            let result = audit::counted(dangling(tree)?.len());
            eprintln!("S21 ms={}", start.elapsed().as_millis());
            result
        }),
        ("S22", {
            let start = std::time::Instant::now();
            let result = identifiers::check(tree);
            eprintln!("S22 ms={}", start.elapsed().as_millis());
            result
        }),
    ]);
    if release {
        let (status, count, note) = pattern::finding(tree, &pattern::read()?);
        rows.extend([
            ("S1", (status, count, note.into())),
            ("S2", audit::guards::scan(tree)?),
            ("S14", audit::guards::publication(tree, &project)?),
        ]);
        let project = project
            .get("name")
            .and_then(toml::Value::as_str)
            .unwrap_or_default();
        rows.extend(audit::reviews::findings(tree, rows["S7"].clone()));
        rows.extend(audit::words::findings(tree, project, allow_override));
    }
    Ok(rows)
}

pub(super) fn run(
    mut tree: Tree,
    release: bool,
    first: bool,
    allow_override: bool,
) -> Result<ExitCode> {
    let read = if tree.problem.is_none() || release {
        load_blobs(&mut tree.files)
    } else {
        Ok(())
    };
    let Ok(rows) = read.and_then(|()| findings(&tree, release, first, allow_override)) else {
        println!("public-readiness: result=error (an input could not be read or the check failed)");
        return Ok(ExitCode::from(2));
    };
    let mut tally = BTreeMap::new();
    for &(id, kind, label) in SURFACES {
        let (status, count, note) = &rows[id];
        *tally.entry(*status).or_insert(0) += 1;
        print!("{id} {kind} {status} {count} {label}");
        if !note.is_empty() {
            print!(" ({note})");
        }
        println!();
    }
    let failed = ["fail", "error"].iter().any(|s| tally.contains_key(s));
    let open = ["unmeasured", "unsigned", "owner-only"]
        .iter()
        .any(|s| tally.contains_key(s));
    let blocked = failed || (release && open);
    let summary = if blocked {
        "not-ready"
    } else if open {
        "no-failures"
    } else {
        "ready"
    };
    let counts = STATUSES
        .iter()
        .map(|s| format!("{s}={}", tally.get(s).unwrap_or(&0)))
        .collect::<Vec<_>>()
        .join(" ");
    let mode = if release { "release" } else { "public" };
    println!(
        "public-readiness: mode={mode} tree={} {counts} excluded={} result={summary}",
        &tree.commit[..12],
        tree.omitted.len()
    );
    Ok(ExitCode::from(u8::from(blocked)))
}
