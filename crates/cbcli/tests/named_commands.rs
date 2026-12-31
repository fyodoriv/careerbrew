//! Each `careerbrew …` command that a text names is a command the program has
//! (#3188). The texts are error messages in the code, docs, skills, commands,
//! scripts and the web app.

use careerbrew_cli::registry::Registry;
use std::path::{Path, PathBuf};

/// What comes before a command in a text.
const BEFORE: [&str; 4] = ["`", "run ", "fix: ", "$ "];

/// Commands the program answers that have no help page of their own.
const NO_HELP_PAGE: [&str; 5] = [
    "where",
    "update",
    "status-sheet",
    "checkup-runs",
    "jobs search",
];

/// Words that only look like a command: the file, then the first unknown word.
const PROSE: [(&str, &str); 3] = [
    ("config/handover-ledger.csv", "from"),
    ("skills/careerbrew-work-day/parts/checkup.md", "repo"),
    ("crates/voice/src/synthetic.rs", "plan"),
];

/// Pages that record old names or name measurements.
const SKIPPED: [&str; 3] = [
    "docs/plans",
    "docs/rust-migration.md",
    "docs/telemetry-tiles.md",
];

#[test]
fn every_command_a_text_names_exists() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let registry = Registry::load().unwrap();
    let mut files = Vec::new();
    for entry in std::fs::read_dir(root.join("crates")).unwrap() {
        collect(&entry.unwrap().path().join("src"), &["rs"], &mut files);
    }
    for folder in ["docs", "skills", "commands"] {
        collect(&root.join(folder), &["md"], &mut files);
    }
    collect(&root.join("scripts"), &["sh"], &mut files);
    collect(&root.join("web/src"), &["ts", "tsx"], &mut files);
    files.push(root.join("config/handover-ledger.csv"));
    for entry in std::fs::read_dir(&root).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_some_and(|e| e == "md") {
            files.push(path);
        }
    }

    let mut seen = 0;
    let mut dead = Vec::new();
    for path in files {
        let name = path.strip_prefix(&root).unwrap().to_string_lossy();
        if SKIPPED.iter().any(|skipped| name.starts_with(skipped)) {
            continue;
        }
        let text = std::fs::read_to_string(&path).unwrap();
        for (number, line) in text.lines().enumerate() {
            // The program prints only the `refuse` rows; the others are history.
            if name == "config/handover-ledger.csv" && !line.ends_with(",refuse,") {
                continue;
            }
            for words in named(line) {
                seen += 1;
                let Some(unknown) = unknown_word(&registry, &words) else {
                    continue;
                };
                if !PROSE.contains(&(name.as_ref(), unknown)) {
                    dead.push(format!(
                        "{name}:{}: careerbrew {}",
                        number + 1,
                        words.join(" ")
                    ));
                }
            }
        }
    }
    assert!(seen > 1000, "the scan found only {seen} commands");
    assert!(dead.is_empty(), "no such command:\n{}", dead.join("\n"));
}

fn collect(folder: &Path, kinds: &[&str], out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return;
    };
    for entry in entries {
        let path = entry.unwrap().path();
        if path.is_dir() {
            if !path.ends_with("node_modules") {
                collect(&path, kinds, out);
            }
        } else if path
            .extension()
            .is_some_and(|e| kinds.iter().any(|kind| e == *kind))
        {
            out.push(path);
        }
    }
}

/// The words after each `careerbrew` that a text presents as a command.
fn named(line: &str) -> Vec<Vec<&str>> {
    let mut out = Vec::new();
    for (at, _) in line.match_indices("careerbrew ") {
        if !BEFORE.iter().any(|before| line[..at].ends_with(before)) {
            continue;
        }
        let mut words = Vec::new();
        for part in line[at + "careerbrew ".len()..].split(' ') {
            let end = part
                .find(|c: char| !(c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-'))
                .unwrap_or(part.len());
            if !part.starts_with(|c: char| c.is_ascii_lowercase()) {
                break;
            }
            words.push(&part[..end]);
            if end < part.len() {
                break;
            }
        }
        if !words.is_empty() {
            out.push(words);
        }
    }
    out
}

/// The first word that no command has, when there is one.
fn unknown_word<'a>(registry: &Registry, words: &[&'a str]) -> Option<&'a str> {
    let joined = words.join(" ");
    if NO_HELP_PAGE
        .iter()
        .any(|own| joined == *own || joined.starts_with(&format!("{own} ")))
    {
        return None;
    }
    let mut path = String::new();
    for word in words {
        let next = format!("{path} {word}").trim_start().to_owned();
        if registry.help(&next).is_none() {
            // A command with no subcommands takes the word as an argument.
            let group = registry
                .help
                .iter()
                .any(|(key, _)| key.starts_with(&format!("{path} ")));
            return (path.is_empty() || group).then_some(*word);
        }
        path = next;
    }
    None
}
