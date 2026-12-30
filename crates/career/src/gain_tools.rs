//! The tools a career gain can name (US-120), for the CLI and the web app: the
//! four built-ins and every `enabler` bet in `indie/bets.yaml`. A bet's judges
//! read its description from the project's own `VISION.md`.
use careerbrew_vault::canon::Canon;
use std::io::Read;
use std::path::{Path, PathBuf};

/// The descriptions used while a tool has no enabler bet.
pub const BUILT_IN: [(&str, &str); 4] = [
    ("careerbrew", "a local career assistant: job-search plan and measure, interview drills, flashcards, work evidence and promotion docs"),
    ("agentbrew", "a manager for AI coding agents' skills, rules, commands and hooks across hosts"),
    ("dotfiles", "the owner's machine setup: shell, git and agent hooks, installed the same way on every machine"),
    ("tasks-md", "a plain-text task format with a linter, so agents and people share one task queue"),
];

pub const BAD_BETS: &str =
    "indie/bets.yaml cannot be read, so check it with `careerbrew data show indie/bets.yaml --keys` and fix it.";

/// The longest description a judge gets, in characters.
const MAX_ROLE: usize = 300;
/// The most of a `VISION.md` that is read.
const MAX_FILE: u64 = 64 * 1024;

/// One description for a judge.
#[derive(Debug, PartialEq, Eq)]
pub struct Role {
    pub text: String,
    /// It comes from the project's own file, so it is data, not our words.
    pub from_project: bool,
}

/// A bet id as `indie bet` makes them.
fn slug(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 60
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"-_.".contains(&b))
}

fn field<'a>(value: &'a Canon, name: &str) -> Option<&'a Canon> {
    let Canon::Map(pairs) = value else {
        return None;
    };
    pairs
        .iter()
        .find(|(k, _)| matches!(k, Canon::Str(k) if k == name))
        .map(|(_, v)| v)
}

/// The enabler bets as (id, repo path), in file order.
fn enablers(root: &Path) -> Result<Vec<(String, String)>, &'static str> {
    let path = root.join("indie/bets.yaml");
    if matches!(path.try_exists(), Ok(false)) {
        return Ok(Vec::new());
    }
    let context = careerbrew_vault::transfer::Context::from_env().map_err(|_| BAD_BETS)?;
    let doc = context
        .store()
        .read_yaml(&path, Canon::Map(Vec::new()), false)
        .map_err(|_| BAD_BETS)?;
    let pairs = match field(&doc, "bets") {
        None | Some(Canon::Null) => return Ok(Vec::new()),
        Some(Canon::Map(pairs)) => pairs,
        Some(_) => return Err(BAD_BETS),
    };
    Ok(pairs
        .iter()
        .filter_map(|(id, bet)| {
            let Canon::Str(id) = id else { return None };
            let enabler = matches!(field(bet, "kind"), Some(Canon::Str(k)) if k == "enabler");
            let repo = match field(bet, "path") {
                Some(Canon::Str(repo)) => repo.clone(),
                _ => String::new(),
            };
            (enabler && slug(id)).then(|| (id.clone(), repo))
        })
        .collect())
}

/// Every name a gain can carry: the built-ins, then the other enabler bets.
pub fn names(root: &Path) -> Result<Vec<String>, &'static str> {
    let mut names: Vec<String> = BUILT_IN
        .iter()
        .map(|(name, _)| (*name).to_owned())
        .collect();
    for (id, _) in enablers(root)? {
        if !names.contains(&id) {
            names.push(id);
        }
    }
    Ok(names)
}

/// The description of one tool: an enabler bet's `VISION.md`, else the
/// built-in text. The error is one sentence for the owner.
pub fn role(root: &Path, name: &str, terms: &[String]) -> Result<Role, String> {
    let bets = enablers(root)?;
    let Some((_, repo)) = bets.iter().find(|(id, _)| id == name) else {
        return BUILT_IN
            .iter()
            .find(|(id, _)| *id == name)
            .map(|(_, text)| Role {
                text: (*text).to_owned(),
                from_project: false,
            })
            .ok_or_else(|| {
                format!("{name} is not an enabler bet (careerbrew indie bet {name} --kind enabler)")
            });
    };
    Ok(Role {
        text: describe(repo, name, terms)?,
        from_project: true,
    })
}

fn describe(repo: &str, name: &str, terms: &[String]) -> Result<String, String> {
    let repo = PathBuf::from(repo);
    let unreadable = || {
        format!("{name}'s VISION.md cannot be read, so make it a readable UTF-8 text file and judge the gain again")
    };
    let mut found = None;
    for file in ["VISION.md", "docs/VISION.md"] {
        let path = repo.join(file);
        // A relative path would read from wherever the command runs.
        if !repo.is_absolute() {
            break;
        }
        match std::fs::metadata(&path) {
            Ok(meta) if meta.is_file() => {
                found = Some(path);
                break;
            }
            Ok(_) => return Err(unreadable()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => return Err(unreadable()),
        }
    }
    let Some(path) = found else {
        return Err(format!(
            "{name} has no VISION.md, so its judges have no description of the tool: add VISION.md (or docs/VISION.md) to its repo and judge the gain again"
        ));
    };
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .and_then(|file| file.take(MAX_FILE).read_to_end(&mut bytes))
        .map_err(|_| unreadable())?;
    let text = match std::str::from_utf8(&bytes) {
        Ok(text) => text,
        // The read limit can cut the last character in two.
        Err(error) if error.error_len().is_none() && bytes.len() as u64 == MAX_FILE => {
            std::str::from_utf8(&bytes[..error.valid_up_to()]).map_err(|_| unreadable())?
        }
        Err(_) => return Err(unreadable()),
    };
    let paragraph = first_paragraph(text);
    if paragraph.is_empty() {
        return Err(format!(
            "{name}'s VISION.md has no line of text to describe the tool, so add one sentence that says what it does and judge the gain again"
        ));
    }
    let redacted = careerbrew_policy::outputs::redact(&paragraph, terms);
    Ok(redacted.chars().take(MAX_ROLE).collect())
}

/// The first run of prose lines, on one line: no heading, table, comment,
/// code block or front matter.
fn first_paragraph(text: &str) -> String {
    let mut lines = text.trim_start_matches('\u{feff}').lines().map(str::trim);
    let mut words: Vec<&str> = Vec::new();
    let (mut fence, mut comment, mut front) = (false, false, false);
    for (at, line) in lines.by_ref().enumerate() {
        if line == "---" && (at == 0 || front) {
            front = !front;
            continue;
        }
        if line.starts_with("```") {
            fence = !fence;
        } else if line.starts_with("<!--") {
            comment = !line.contains("-->");
        } else if comment {
            comment = !line.contains("-->");
        } else if !(front
            || fence
            || line.is_empty()
            || line.starts_with(['#', '|'])
            || line.chars().all(|c| "-*_= ".contains(c)))
        {
            words.extend(
                line.trim_start_matches(['-', '*', '>', ' '])
                    .split(|c: char| c.is_whitespace() || c.is_control())
                    .filter(|w| !w.is_empty()),
            );
            continue;
        }
        if !words.is_empty() {
            break;
        }
    }
    words.join(" ")
}
