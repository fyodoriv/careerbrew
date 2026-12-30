//! S10 reads locked versions and local license metadata without running an interpreter.
use super::{allow_rules, Finding, Tree, BAD_ALLOW};
use serde_json::Value as Json;
use std::{
    collections::{BTreeMap, BTreeSet},
    env, fs, io,
    path::{Path, PathBuf},
};
use toml::Value as Toml;

type Licences = BTreeMap<String, Option<String>>;
const LOCKS: [(&str, &str, &str); 3] = [
    ("python", "pyproject.toml", "uv.lock"),
    ("rust", "Cargo.toml", "Cargo.lock"),
    ("web", "web/package.json", "web/package-lock.json"),
];
const OK: &[&str] = &[
    "mit",
    "mit-0",
    "apache-2.0",
    "bsd-2-clause",
    "bsd-3-clause",
    "isc",
    "0bsd",
    "unlicense",
    "zlib",
    "cc0-1.0",
    "bsl-1.0",
    "psf-2.0",
    "python-2.0",
    "unicode-3.0",
    "unicode-dfs-2016",
    "blueoak-1.0.0",
];
use std::sync::LazyLock;
static DIST_NAME: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(r"[-_.]+").unwrap());
static TOKEN: LazyLock<regex::Regex> =
    LazyLock::new(|| regex::Regex::new(r"[()]|[A-Za-z0-9.+-]+").unwrap());

fn canonical(text: &str) -> &str {
    match text.trim().to_ascii_lowercase().as_str() {
        "mit license" => "MIT",
        "apache software license"
        | "apache 2.0"
        | "apache license 2.0"
        | "apache license, version 2.0" => "Apache-2.0",
        "isc license" | "isc license (iscl)" => "ISC",
        "python software foundation license" => "PSF-2.0",
        "the unlicense (unlicense)" => "Unlicense",
        "mozilla public license 2.0 (mpl 2.0)" => "MPL-2.0",
        "gnu lesser general public license v3 or later (lgplv3+)" => "LGPL-3.0-or-later",
        _ => text.trim(),
    }
}

fn licence_id(text: &str) -> String {
    let compact: String = canonical(text)
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();
    let mut id = compact.as_str();
    while let Some(inner) = id
        .strip_prefix('(')
        .and_then(|s| s.strip_suffix(')'))
        .filter(|s| !s.contains('('))
    {
        id = inner;
    }
    if id.is_empty() {
        "unknown".into()
    } else {
        id.into()
    }
}

#[derive(PartialEq)]
enum Verdict {
    Allowed,
    Unknown,
    Denied,
    Unfetched,
}

fn verdict(text: &str) -> Verdict {
    fn expression(
        tokens: &mut std::iter::Peekable<std::slice::Iter<'_, &str>>,
        priority: u8,
        depth: u8,
    ) -> Option<bool> {
        if depth > 80 {
            return None;
        }
        let mut allowed = match *tokens.next()? {
            "(" => {
                let inner = expression(tokens, 0, depth + 1)?;
                (*tokens.next()? == ")").then_some(inner)?
            }
            word if [")", "AND", "OR", "WITH"]
                .iter()
                .any(|op| word.eq_ignore_ascii_case(op)) =>
            {
                return None
            }
            word => {
                if tokens.next_if(|s| s.eq_ignore_ascii_case("with")).is_some() {
                    tokens.next();
                }
                OK.contains(&word.to_ascii_lowercase().as_str())
            }
        };
        while let Some(op) = tokens.peek() {
            let precedence = if op.eq_ignore_ascii_case("or") {
                1
            } else if op.eq_ignore_ascii_case("and") {
                2
            } else {
                break;
            };
            if precedence <= priority {
                break;
            }
            tokens.next();
            let rhs = expression(tokens, precedence, depth + 1)?;
            allowed = if precedence == 1 {
                allowed || rhs
            } else {
                allowed && rhs
            };
        }
        Some(allowed)
    }
    let normalized = canonical(text).replace('/', " OR ");
    let tokens: Vec<_> = TOKEN.find_iter(&normalized).map(|m| m.as_str()).collect();
    if tokens.concat()
        != normalized
            .chars()
            .filter(|c| !c.is_whitespace())
            .collect::<String>()
    {
        return Verdict::Unknown;
    }
    let mut tokens = tokens.iter().peekable();
    match (expression(&mut tokens, 0, 0), tokens.next()) {
        (Some(true), None) => Verdict::Allowed,
        (Some(false), None) => Verdict::Denied,
        _ => Verdict::Unknown,
    }
}

fn toml(tree: &Tree, path: &str) -> Option<Toml> {
    toml::from_str(std::str::from_utf8(&tree.files.get(path)?.bytes).ok()?).ok()
}

fn json(tree: &Tree, path: &str) -> Option<Json> {
    serde_json::from_slice(&tree.files.get(path)?.bytes).ok()
}

fn name(value: &str) -> String {
    DIST_NAME.replace_all(value, "-").to_ascii_lowercase()
}

fn children(dir: &Path) -> io::Result<Vec<PathBuf>> {
    let entries = match dir.read_dir() {
        Ok(entries) => entries,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(vec![]),
        Err(e) => return Err(e),
    };
    let mut paths = entries
        .map(|r| r.map(|e| e.path()))
        .collect::<io::Result<Vec<_>>>()?;
    paths.sort();
    Ok(paths)
}

fn installed() -> io::Result<BTreeMap<(String, String), String>> {
    // PYTHONPATH is also where the synthetic fixture puts its installed metadata.
    let mut dirs: Vec<_> =
        env::split_paths(&env::var_os("PYTHONPATH").unwrap_or_default()).collect();
    for p in children(Path::new(".venv/lib"))? {
        if p.file_name()
            .is_some_and(|n| n.as_encoded_bytes().starts_with(b"python"))
        {
            dirs.push(p.join("site-packages"));
        }
    }
    let mut result = BTreeMap::new();
    for dir in dirs {
        for p in children(&dir)? {
            let file = match p.extension().and_then(|s| s.to_str()) {
                Some("dist-info") => p.join("METADATA"),
                Some("egg-info") if p.is_file() => p,
                Some("egg-info") => p.join("PKG-INFO"),
                _ => continue,
            };
            let Ok(text) = fs::read_to_string(file) else {
                continue;
            };
            let mut headers: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
            for line in text.lines().take_while(|ln| !ln.is_empty()) {
                if let Some((key, value)) = line.split_once(':') {
                    headers.entry(key).or_default().push(value.trim());
                }
            }
            if let (Some(n), Some(v)) = (headers.get("Name"), headers.get("Version")) {
                let first = |k| {
                    headers
                        .get(k)
                        .map(|values| values[0])
                        .filter(|s| !s.is_empty())
                };
                let classifiers = headers
                    .get("Classifier")
                    .into_iter()
                    .flatten()
                    .filter(|c| c.starts_with("License ::"))
                    .filter_map(|s| s.rsplit("::").next())
                    .map(|c| format!("({})", canonical(c)))
                    .collect::<Vec<_>>()
                    .join(" AND ");
                let licence = first("License-Expression")
                    .or((!classifiers.is_empty()).then_some(classifiers.as_str()))
                    .or_else(|| first("License"))
                    .unwrap_or_default();
                result
                    .entry((name(n[0]), v[0].into()))
                    .or_insert_with(|| licence.into());
            }
        }
    }
    Ok(result)
}

fn python(tree: &Tree) -> Option<Licences> {
    let lock = toml(tree, LOCKS[0].2)?;
    let packages = lock
        .get("package")?
        .as_array()?
        .iter()
        .map(|p| Some((name(p.get("name")?.as_str()?), p)))
        .collect::<Option<BTreeMap<_, _>>>()?;
    let roots: BTreeSet<_> = packages
        .iter()
        .filter_map(|(n, p)| {
            let source = p.get("source")?;
            (source.get("editable").is_some() || source.get("virtual").is_some())
                .then_some(n.clone())
        })
        .collect();
    if roots.is_empty() {
        return None;
    }
    let mut todo: Vec<_> = roots.iter().cloned().map(|n| (n, String::new())).collect();
    let mut seen = BTreeSet::new();
    let mut walked = BTreeSet::new();
    while let Some((n, extra)) = todo.pop() {
        if !walked.insert((n.clone(), extra.clone())) {
            continue;
        }
        let Some(package) = packages.get(&n) else {
            continue;
        };
        let deps = if extra.is_empty() {
            package.get("dependencies")
        } else {
            package
                .get("optional-dependencies")
                .and_then(|d| d.get(&extra))
        };
        for dep in deps.and_then(Toml::as_array).into_iter().flatten() {
            let n = name(dep.get("name")?.as_str()?);
            seen.insert(n.clone());
            todo.push((n.clone(), String::new()));
            for e in dep
                .get("extra")
                .and_then(Toml::as_array)
                .into_iter()
                .flatten()
            {
                todo.push((n.clone(), e.as_str()?.into()));
            }
        }
    }
    let installed = installed().ok()?;
    let mut out = BTreeMap::new();
    for n in seen.difference(&roots) {
        let key = packages
            .get(n)
            .and_then(|p| p.get("version"))
            .and_then(Toml::as_str)
            .map(|v| (n.clone(), v.into()));
        // A present but empty licence is unknown. An absent record cannot be waived.
        out.insert(n.clone(), key.and_then(|k| installed.get(&k)).cloned());
    }
    Some(out)
}

fn rust(tree: &Tree) -> Option<Licences> {
    let root = env::var_os("CARGO_HOME")
        .filter(|p| !p.is_empty())
        .map(PathBuf::from)
        .or_else(|| env::var_os("HOME").map(|p| Path::new(&p).join(".cargo")))?;
    let sources = children(&root.join("registry/src")).ok()?;
    let lock = toml(tree, LOCKS[1].2)?;
    let mut out = BTreeMap::new();
    for p in lock.get("package")?.as_array()? {
        let Some(source) = p.get("source") else {
            continue;
        };
        let registry =
            source.as_str()?.starts_with("registry+") || source.as_str()?.starts_with("sparse+");
        let (n, v) = (p.get("name")?.as_str()?, p.get("version")?.as_str()?);
        if [n, v].iter().any(|s| s.contains(['/', '\\'])) {
            return None;
        }
        let dirs = sources.iter().map(|d| d.join(format!("{n}-{v}")));
        let mut licence = (!registry || dirs.clone().any(|dir| dir.is_dir())).then(String::new);
        for dir in dirs {
            if let Some(data) = fs::read_to_string(dir.join("Cargo.toml"))
                .ok()
                .and_then(|s| toml::from_str::<Toml>(&s).ok())
            {
                licence = Some(
                    data.get("package")
                        .and_then(|p| p.get("license"))
                        .and_then(Toml::as_str)
                        .unwrap_or_default()
                        .into(),
                );
                break;
            }
        }
        out.insert(format!("{n}@{v}"), licence);
    }
    Some(out)
}

fn web(tree: &Tree) -> Option<Licences> {
    let lock = json(tree, LOCKS[2].2)?;
    let mut out = BTreeMap::new();
    for (path, p) in lock["packages"].as_object()? {
        if path.is_empty()
            || p["dev"].as_bool().unwrap_or(false)
            || p["link"].as_bool().unwrap_or(false)
        {
            continue;
        }
        let name = path.rsplit("node_modules/").next()?;
        let version = p["version"].as_str()?;
        let licence = Some(p["license"].as_str().unwrap_or_default().to_owned());
        out.entry(format!("{name}@{version}"))
            .and_modify(|prior| {
                if *prior != licence {
                    *prior = Some(String::new());
                }
            })
            .or_insert(licence);
    }
    Some(out)
}

fn own_gaps(tree: &Tree) -> Option<usize> {
    let mut gaps = usize::from(
        tree.files
            .get("LICENSE")
            .is_none_or(|b| String::from_utf8_lossy(&b.bytes).trim().is_empty()),
    );
    if tree.files.contains_key("Cargo.toml") {
        let manifest = toml(tree, "Cargo.toml")?;
        let workspace = manifest.get("workspace");
        let metadata = workspace
            .and_then(|w| w.get("metadata"))
            .and_then(|m| m.get("careerbrew"));
        gaps += usize::from(
            metadata
                .and_then(|m| m.get("license"))
                .and_then(Toml::as_str)
                .is_none_or(|v| v.trim().is_empty()),
        );
        let shared = workspace
            .and_then(|w| w.get("package"))
            .and_then(|p| p.get("license"))
            .is_some();
        if let Some(p) = manifest.get("package") {
            gaps += usize::from(p.get("license").is_none() && !shared);
        }
        for member in workspace
            .and_then(|w| w.get("members"))
            .and_then(Toml::as_array)
            .into_iter()
            .flatten()
        {
            let member = member.as_str()?;
            let path = format!("{member}/Cargo.toml");
            let manifests: Vec<&str> = if member.contains(['*', '?', '[']) {
                let pattern = glob::Pattern::new(&path).ok()?;
                tree.files
                    .keys()
                    .filter(|f| {
                        pattern.matches_with(
                            f,
                            glob::MatchOptions {
                                require_literal_separator: true,
                                ..glob::MatchOptions::new()
                            },
                        )
                    })
                    .map(String::as_str)
                    .collect()
            } else {
                vec![&path]
            };
            for path in manifests {
                let package = toml(tree, path).and_then(|v| v.get("package").cloned());
                gaps += usize::from(package.is_none_or(|p| p.get("license").is_none() && !shared));
            }
        }
    }
    if tree.files.contains_key("web/package.json") {
        gaps += usize::from(
            json(tree, "web/package.json")?["license"]
                .as_str()
                .is_none_or(str::is_empty),
        );
    }
    Some(gaps)
}

pub(super) fn check(tree: &Tree) -> Finding {
    let Some(rules) = allow_rules(tree, "S10") else {
        return ("error", 0, BAD_ALLOW.into());
    };
    let missing = LOCKS
        .iter()
        .filter(|(_, manifest, lock)| {
            *lock != "uv.lock"
                && tree.files.contains_key(*manifest)
                && !tree.files.contains_key(*lock)
        })
        .count();
    if missing != 0 {
        return ("error", missing, "a manifest has no lock file".into());
    }
    let mut found = BTreeMap::new();
    let mut totals = vec![];
    for ((ecosystem, _, lock), read) in
        LOCKS
            .into_iter()
            .zip([python as fn(&Tree) -> Option<Licences>, rust, web])
    {
        if lock == "uv.lock" && !tree.files.contains_key(lock) {
            continue;
        }
        let licences = if tree.files.contains_key(lock) {
            let Some(licences) = read(tree) else {
                return ("error", 0, "a lock file cannot be read".into());
            };
            if licences.is_empty() {
                return ("error", 0, "a lock file names no dependency".into());
            }
            licences
        } else {
            BTreeMap::new()
        };
        totals.push(format!("{ecosystem}={}", licences.len()));
        found.extend(
            licences
                .into_iter()
                .map(|(name, licence)| (format!("{ecosystem}:{name}"), licence)),
        );
    }
    if found.is_empty() {
        return ("error", 0, "the lock files name no dependency".into());
    }
    let mut allowed = BTreeMap::new();
    for (key, rest) in rules {
        let Some((licence, _)) = rest
            .split_once(char::is_whitespace)
            .filter(|(_, reason)| !reason.trim().is_empty())
        else {
            return (
                "error",
                0,
                "an allow line has no licence or no reason".into(),
            );
        };
        if !key.starts_with("python:") || tree.files.contains_key("uv.lock") {
            allowed.insert(key, licence);
        }
    }
    let (mut unknown, mut denied, mut unfetched, mut waived, mut used) = (0, 0, 0, 0, 0);
    let mut missing_python = 0;
    for (key, licence) in found {
        match licence.as_deref().map_or(Verdict::Unfetched, verdict) {
            Verdict::Allowed => continue,
            Verdict::Unknown | Verdict::Denied => {
                if let Some(expected) = allowed.get(key.as_str()) {
                    used += 1;
                    if licence.as_deref().map(licence_id).as_deref() == Some(*expected) {
                        waived += 1;
                        continue;
                    }
                }
                if licence.as_deref().map(verdict) == Some(Verdict::Denied) {
                    denied += 1;
                } else {
                    unknown += 1;
                }
            }
            Verdict::Unfetched => {
                used += usize::from(allowed.contains_key(key.as_str()));
                unfetched += 1;
                missing_python += usize::from(key.starts_with("python:"));
            }
        }
    }
    if allowed.len() != used {
        return (
            "error",
            allowed.len() - used,
            "an allow line matches no dependency that needs it".into(),
        );
    }
    let own = own_gaps(tree).unwrap_or(1);
    let hits = unknown + denied + unfetched + own;
    let mut note = format!(
        "{} unknown={unknown} denied={denied} own={own} allowed={waived}",
        totals.join(" ")
    );
    if unfetched != 0 {
        let hint = if missing_python == 0 {
            "run `cargo fetch --locked`"
        } else if missing_python == unfetched {
            "run `uv sync --locked` to install Python packages"
        } else {
            "run `uv sync --locked` to install Python packages and `cargo fetch --locked` for crates"
        };
        note.push_str(&format!(" not-fetched={unfetched} ({hint})"));
    }
    (if hits == 0 { "pass" } else { "fail" }, hits, note)
}
