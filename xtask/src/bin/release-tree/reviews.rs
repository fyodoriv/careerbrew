//! Read review records from the selected commit. Never create or update them.
use super::{inventory, Finding, Tree};
use crate::SIGNATURES;
use chrono::NaiveDate;
use regex::Regex;
use std::{collections::BTreeMap, io, process::ExitCode};

const SURFACES: [&str; 7] = ["S4", "S5", "S6", "S7", "S8", "S9", "S18"];
const HEADER: &str = "# Public readiness review signatures

One line per review surface: `<surface> <reviewer> <date> <findings-left> <tree-hash>`.
`scripts/public-readiness.sh --tree-hash` prints the hash. No other text may follow this header.

";

fn records(source: &str) -> Option<BTreeMap<&str, (usize, &str)>> {
    let body = source.strip_prefix(HEADER)?;
    if !body.is_empty() && !body.ends_with('\n') {
        return None;
    }
    let entry =
        Regex::new(r"^(S\d+) judge-\d+ ([0-9]{4}-[0-9]{2}-[0-9]{2}) ([0-9]+) ([0-9a-f]{64})$")
            .unwrap();
    let mut result = BTreeMap::new();
    for line in careerbrew_policy::text::splitlines(body) {
        let fields = entry.captures(line)?;
        let surface = fields.get(1)?.as_str();
        if !SURFACES.contains(&surface) || fields[2].starts_with("0000") {
            return None;
        }
        NaiveDate::parse_from_str(&fields[2], "%Y-%m-%d").ok()?;
        let findings = fields[3].parse().ok()?;
        if result
            .insert(surface, (findings, fields.get(4)?.as_str()))
            .is_some()
        {
            return None;
        }
    }
    Some(result)
}

fn status(entries: Option<&BTreeMap<&str, (usize, &str)>>, surface: &str, hash: &str) -> Finding {
    let Some(entries) = entries else {
        return (
            "fail",
            1,
            "the signature file is missing or holds other text".into(),
        );
    };
    match entries.get(surface) {
        None => ("fail", 1, "no signature".into()),
        Some((_, pinned)) if *pinned != hash => {
            ("fail", 1, "the signature is for another tree".into())
        }
        Some((0, _)) => ("pass", 0, "signed".into()),
        Some((n, _)) => ("fail", *n, "findings left".into()),
    }
}

pub fn findings(tree: &Tree, binary_check: Finding) -> BTreeMap<&'static str, Finding> {
    let entries = tree
        .files
        .get(SIGNATURES)
        .and_then(|blob| std::str::from_utf8(&blob.bytes).ok())
        .and_then(records);
    let hash = tree.review_hash();
    let mut results = SURFACES
        .into_iter()
        .map(|id| (id, status(entries.as_ref(), id, &hash)))
        .collect::<BTreeMap<_, _>>();
    // S7 requires both a review of this tree and a clean inventory.
    if binary_check.1 != 0 {
        results.insert("S7", binary_check);
    }
    results
}

pub fn run(tree: &Tree) -> io::Result<ExitCode> {
    let results = findings(tree, inventory(tree));
    let failed = results.values().any(|(state, _, _)| *state != "pass");
    println!("{}", serde_json::to_string(&results)?);
    Ok(ExitCode::from(u8::from(failed)))
}
