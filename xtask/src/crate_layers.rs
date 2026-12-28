//! `crate-layers` (#1166): a lower crate layer never uses a higher one.
//!
//! It also prints the crates that the diff against main reaches. That line is
//! a report: CI still tests every crate.
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
    process::{Command, ExitCode},
};

const LAYERS: &str = "config/rust-layers.json";

struct Crate {
    dir: String,
    uses: BTreeSet<String>,
}

struct Layers {
    /// Layer names, lowest first, each with its crates.
    layers: Vec<(String, Vec<String>)>,
    /// Paths inside one crate that another crate reads.
    shared: Vec<String>,
}

pub fn command(args: &[std::ffi::OsString]) -> ExitCode {
    let root = match args {
        [] => Path::new("."),
        [flag, dir] if flag == "--repo" => Path::new(dir),
        _ => {
            eprintln!("usage: crate-layers [--repo DIR]");
            return ExitCode::from(2);
        }
    };
    match check(root) {
        Ok(errors) if errors.is_empty() => ExitCode::SUCCESS,
        Ok(errors) => {
            for error in errors {
                eprintln!("crate-layers: {error}");
            }
            ExitCode::FAILURE
        }
        Err(reason) => {
            eprintln!("crate-layers: {reason}");
            ExitCode::FAILURE
        }
    }
}

fn check(root: &Path) -> Result<Vec<String>, String> {
    let crates = workspace(root)?;
    let layers = read_layers(root)?;
    let mut level = BTreeMap::new();
    let mut errors = Vec::new();
    for (index, (layer, names)) in layers.layers.iter().enumerate() {
        for name in names {
            if !crates.contains_key(name) {
                errors.push(format!("{LAYERS} names {name}, which is not a crate"));
            }
            if level.insert(name.as_str(), (index, layer)).is_some() {
                errors.push(format!("{LAYERS} names {name} twice"));
            }
        }
    }
    let mut edges = 0;
    for (name, one) in &crates {
        let Some(&(from, from_layer)) = level.get(name.as_str()) else {
            errors.push(format!("{name} has no layer in {LAYERS}"));
            continue;
        };
        for used in &one.uses {
            edges += 1;
            println!("{name} -> {used}");
            if let Some(&(to, to_layer)) = level.get(used.as_str()) {
                if from < to {
                    errors.push(format!(
                        "{name} ({from_layer}) must not use {used} ({to_layer})"
                    ));
                }
            }
        }
    }
    println!("crate layers: {} crates, {edges} edges", crates.len());
    // The first name wins a tie, so every checkout prints the same crate.
    let mut widest: Option<(&str, usize)> = None;
    for name in crates.keys() {
        let count = reached(&crates, [name.as_str()]).len() - 1;
        if widest.is_none_or(|(_, most)| count > most) {
            widest = Some((name, count));
        }
    }
    if let Some((name, count)) = widest {
        println!("widest crate: {name}, a change in it rebuilds {count} other crates");
    }
    println!("{}", affected_line(root, &crates, &layers.shared));
    Ok(errors)
}

/// The given crates and every crate that uses one of them.
fn reached<'a>(
    crates: &'a BTreeMap<String, Crate>,
    seeds: impl IntoIterator<Item = &'a str>,
) -> BTreeSet<&'a str> {
    let mut found: BTreeSet<&str> = seeds.into_iter().collect();
    loop {
        let more: Vec<&str> = crates
            .iter()
            .filter(|(name, one)| {
                !found.contains(name.as_str())
                    && one.uses.iter().any(|used| found.contains(used.as_str()))
            })
            .map(|(name, _)| name.as_str())
            .collect();
        if more.is_empty() {
            return found;
        }
        found.extend(more);
    }
}

/// One log line. Anything that is not clearly one crate's file reaches all.
fn affected_line(root: &Path, crates: &BTreeMap<String, Crate>, shared: &[String]) -> String {
    let total = crates.len();
    let all = |reason: String| format!("affected crates: {total}/{total} (all: {reason})");
    let paths = match changed(root) {
        Ok(paths) if paths.is_empty() => return all("no change against main".into()),
        Ok(paths) => paths,
        Err(reason) => return all(reason),
    };
    let mut seeds = BTreeSet::new();
    for path in &paths {
        if shared
            .iter()
            .any(|prefix| path.starts_with(prefix.as_str()))
        {
            return all(format!("{path} is read by another crate"));
        }
        let owner = crates.iter().find(|(_, one)| {
            path.strip_prefix(one.dir.as_str())
                .is_some_and(|rest| rest.starts_with('/'))
        });
        match owner {
            Some((name, _)) => seeds.insert(name.as_str()),
            None => return all(format!("no crate owns {path}")),
        };
    }
    let found = reached(crates, seeds);
    let names = found.iter().copied().collect::<Vec<_>>().join(" ");
    format!("affected crates: {}/{total}: {names}", found.len())
}

fn output(root: &Path, program: &str, args: &[&str]) -> Result<String, String> {
    let out = Command::new(program)
        .current_dir(root)
        .args(args)
        .output()
        .map_err(|_| format!("cannot run {program}"))?;
    if !out.status.success() {
        return Err(format!(
            "{program} {} failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    String::from_utf8(out.stdout).map_err(|_| format!("{program} printed bytes that are not text"))
}

/// Both names of a moved file, from where this branch left main.
fn changed(root: &Path) -> Result<Vec<String>, String> {
    let base = output(
        root,
        "git",
        &["merge-base", "refs/remotes/origin/main", "HEAD"],
    )
    .map_err(|_| "cannot find where this branch left main".to_owned())?;
    let diff = [
        "diff",
        "--no-renames",
        "--name-only",
        "-z",
        base.trim(),
        "HEAD",
        "--",
    ];
    Ok(output(root, "git", &diff)?
        .split_terminator('\0')
        .map(str::to_owned)
        .collect())
}

/// The workspace crates and the workspace crates each one declares, of every
/// kind: normal, dev and build.
fn workspace(root: &Path) -> Result<BTreeMap<String, Crate>, String> {
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
    let args = [
        "metadata",
        "--locked",
        "--offline",
        "--no-deps",
        "--format-version",
        "1",
    ];
    let meta: Value = serde_json::from_str(&output(root, &cargo, &args)?)
        .map_err(|_| "cargo metadata printed bad JSON".to_owned())?;
    let base = meta["workspace_root"]
        .as_str()
        .ok_or("cargo metadata has no workspace_root")?;
    let packages = meta["packages"]
        .as_array()
        .ok_or("cargo metadata has no packages")?;
    let mut found = BTreeMap::new();
    for package in packages {
        let (Some(name), Some(manifest)) = (
            package["name"].as_str(),
            package["manifest_path"].as_str().map(Path::new),
        ) else {
            return Err("cargo metadata has a package with no name or manifest".into());
        };
        let dir = manifest
            .parent()
            .and_then(|dir| dir.strip_prefix(base).ok())
            .and_then(Path::to_str)
            .ok_or_else(|| format!("{name} is outside the workspace folder"))?;
        let uses = package["dependencies"]
            .as_array()
            .into_iter()
            .flatten()
            // Only a path dependency is a workspace crate.
            .filter(|dep| dep["path"].is_string())
            .filter_map(|dep| dep["name"].as_str().map(str::to_owned))
            .collect();
        let dir = dir.to_owned();
        found.insert(name.to_owned(), Crate { dir, uses });
    }
    Ok(found)
}

fn read_layers(root: &Path) -> Result<Layers, String> {
    let bad = || format!("{LAYERS} needs \"layers\" (name and crates) and \"shared\" (paths)");
    let text =
        fs::read_to_string(root.join(LAYERS)).map_err(|_| format!("cannot read {LAYERS}"))?;
    let file: Value = serde_json::from_str(&text).map_err(|_| bad())?;
    let strings = |value: &Value| -> Option<Vec<String>> {
        value
            .as_array()?
            .iter()
            .map(|item| item.as_str().map(str::to_owned))
            .collect()
    };
    let layers = file["layers"]
        .as_array()
        .ok_or_else(bad)?
        .iter()
        .map(|layer| {
            Some((
                layer["name"].as_str()?.to_owned(),
                strings(&layer["crates"])?,
            ))
        })
        .collect::<Option<Vec<_>>>()
        .ok_or_else(bad)?;
    let shared = strings(&file["shared"]).ok_or_else(bad)?;
    Ok(Layers { layers, shared })
}
