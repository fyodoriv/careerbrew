//! Public S3. Markers live only for this audit. Never print a marker or a matching path.
use super::{counted, Finding, Tree};
use careerbrew_policy::text;
use regex::Regex;
use std::{borrow::Cow, collections::BTreeSet, env};
use unicode_normalization::UnicodeNormalization;

const SOURCES: [&str; 5] = [
    careerbrew_xtask::project::ROOT,
    "README.md",
    "INSTALL.md",
    "CONTRIBUTING.md",
    "scripts/install.sh",
];

fn content<'a>(tree: &'a Tree, name: &str) -> Cow<'a, str> {
    tree.files
        .get(name)
        .map(|file| String::from_utf8_lossy(&file.bytes))
        .unwrap_or_default()
}

pub(super) fn fold(value: &str) -> String {
    if value.is_ascii() {
        return value.to_ascii_lowercase();
    }
    let normalized: String = value.nfc().collect();
    icu_casemap::CaseMapper::new()
        .fold_string(&normalized)
        .into_owned()
}

pub(super) fn project_links<'a>(
    tree: &Tree,
    project: &'a toml::Table,
) -> Result<(&'a str, Vec<String>), &'static str> {
    let missing = "no link names the owner's GitHub user";
    let name = project
        .get("name")
        .and_then(|n| n.as_str())
        .filter(|n| !n.is_empty())
        .ok_or(missing)?;
    let link = Regex::new(&format!(
        r"github\.com[/:]([A-Za-z0-9-]+)/{}\b",
        regex::escape(name)
    ))
    .map_err(|_| "project name too large")?;
    let mut users = Vec::new();
    for path in SOURCES {
        for capture in link.captures_iter(&content(tree, path)) {
            users.push(capture[1].to_owned());
        }
    }
    if users.is_empty() {
        return Err(missing);
    }
    Ok((name, users))
}

fn markers(
    tree: &Tree,
    project: &toml::Table,
    release: bool,
) -> Result<BTreeSet<String>, &'static str> {
    let mut found = BTreeSet::new();
    if let Some(authors) = project.get("authors") {
        for author in authors.as_array().ok_or("invalid project authors")? {
            let fields = author.as_table().ok_or("invalid project author")?;
            for field in ["name", "email"] {
                if let Some(value) = fields.get(field) {
                    let value = value.as_str().ok_or("invalid project author")?;
                    if !value.is_empty() {
                        found.insert(value.to_owned());
                        if field == "name" {
                            found.extend(text::split(value).into_iter().map(str::to_owned));
                        }
                    }
                }
            }
        }
    }
    if found.is_empty() {
        return Ok(found);
    }
    let (_, users) = project_links(tree, project)?;
    found.extend(users);
    // Public mode never infers an account from the machine running the audit.
    let account = env::var("PUBLIC_READINESS_ACCOUNT")
        .ok()
        .filter(|s| !s.is_empty());
    let account = account.or_else(|| {
        release
            .then(|| {
                ["LOGNAME", "USER", "LNAME", "USERNAME"]
                    .into_iter()
                    .find_map(|k| env::var(k).ok().filter(|s| !s.is_empty()))
                    .or_else(|| {
                        super::super::Command::new("id")
                            .arg("-un")
                            .output()
                            .ok()
                            .filter(|o| o.status.success())
                            .and_then(|o| String::from_utf8(o.stdout).ok())
                            .map(|s| s.trim_end().to_owned())
                    })
            })
            .flatten()
    });
    found.extend(account);
    let normalized: BTreeSet<_> = found
        .iter()
        .map(|s| text::strip(s))
        .filter(|s| !s.is_empty())
        .map(text::lower)
        .collect();
    if normalized.iter().any(|m| text::len(m) < 3) {
        return Err("an owner marker is shorter than 3 characters");
    }
    Ok(normalized)
}

fn exceptions(source: &str) -> Option<BTreeSet<&str>> {
    let start = Regex::new(r"^S\d+(?:\s|$)").unwrap();
    let rule = Regex::new(r"^(S\d+) (\S+)(?: (.*))?$").unwrap();
    let mut paths = BTreeSet::new();
    for line in text::splitlines(source).into_iter().map(text::strip) {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if start.is_match(line) {
            let parts = rule.captures(line)?;
            if line.contains("  ")
                || line.contains('\t')
                || (&parts[1] == "S3" && parts.get(3).is_none())
            {
                return None;
            }
        } else {
            paths.insert(line);
        }
    }
    Some(paths)
}

pub(crate) fn check(tree: &Tree, project: &toml::Table, release: bool) -> Finding {
    let markers = match markers(tree, project, release) {
        Err(note) => return ("error", 0, note.into()),
        Ok(m) if m.is_empty() => {
            return (
                "fail",
                0,
                format!("no author in {}", careerbrew_xtask::project::ROOT),
            )
        }
        Ok(m) => m,
    };
    let allow = content(tree, "config/public-readiness-allow.txt");
    let Some(paths) = exceptions(&allow) else {
        return (
            "error",
            0,
            "an allow line is malformed or has no reason".into(),
        );
    };
    let terms = markers
        .iter()
        .map(|m| regex::escape(&fold(m)))
        .collect::<Vec<_>>()
        .join("|");
    // Only presence matters, so consuming a bounding character is safe.
    let Ok(words) = Regex::new(&format!(r"(?:^|[^a-z0-9])(?:{terms})(?:$|[^a-z0-9])")) else {
        return ("error", 0, "owner markers too large".into());
    };
    let home = regex::bytes::Regex::new(r"/(?:Users|home)/[A-Za-z0-9._-]").unwrap();
    let hits = tree
        .files
        .iter()
        .filter(|(path, file)| {
            !paths.contains(path.as_str())
                && (words.is_match(&fold(path))
                    || (!file.bytes.contains(&0)
                        && (home.is_match(&file.bytes)
                            || words.is_match(&fold(&String::from_utf8_lossy(&file.bytes))))))
        })
        .count();
    counted(hits)
}
