//! Ranked project identity, configured ticket keys and score bonuses.

use crate::{field, read_yaml, text, write_yaml, ProjectError, Result};
use regex::Regex;
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::path::Path;

pub const BONUS: f64 = 3.0;
const STANDARDS: &[&str] = &[
    "AES", "ANSI", "CVE", "CWE", "ECMA", "IEC", "IEEE", "ISO", "PEP", "RFC", "RSA", "SHA", "TLS",
    "UCS", "UTF",
];

pub fn entries(root: &Path) -> Result<Vec<Value>> {
    let mut settings = read_yaml(root, "settings.yaml", json!({}))?;
    careerbrew_setup::team_settings::under_saved(root, &mut settings)
        .map_err(|_| ProjectError::value("cannot read the team settings"))?;
    let raw = field(&settings, "project_priority")
        .cloned()
        .unwrap_or_else(|| json!([]));
    Ok(entries_from(&raw))
}

/// Parse a saved or inherited project priority setting.
pub fn entries_from(raw: &Value) -> Vec<Value> {
    let values = match raw {
        Value::Array(_) => crate::strings(Some(raw)),
        Value::String(value) => value
            .split(',')
            .map(|item| item.trim().to_owned())
            .filter(|item| !item.is_empty())
            .collect(),
        _ => Vec::new(),
    };
    values
        .iter()
        .enumerate()
        .map(|(index, raw)| {
            let (name, patterns) = raw.split_once('=').unwrap_or((raw.as_str(), ""));
            let matches = if patterns.is_empty() {
                vec![name.to_owned()]
            } else {
                patterns
                    .split('|')
                    .filter(|item| !item.is_empty())
                    .map(str::to_owned)
                    .collect::<Vec<_>>()
            };
            json!({"name": name, "rank": index + 1, "match": matches})
        })
        .collect()
}

fn setting_text(entries: &[Value]) -> String {
    entries
        .iter()
        .map(|entry| {
            let name = text(field(entry, "name"));
            let matches = crate::strings(field(entry, "match"));
            if matches == [name.clone()] {
                name
            } else {
                format!("{name}={}", matches.join("|"))
            }
        })
        .collect::<Vec<_>>()
        .join(", ")
}

fn write_entries(root: &Path, entries: &[Value]) -> Result<()> {
    let path = root.join("settings.yaml");
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    careerbrew_vault::lock::with_lock(&path, || -> Result<()> {
        let mut settings = read_yaml(root, "settings.yaml", json!({}))?;
        if entries.is_empty() {
            settings
                .as_object_mut()
                .expect("settings object")
                .remove("project_priority");
        } else {
            settings["project_priority"] = json!(setting_text(entries)
                .split(", ")
                .map(str::to_owned)
                .collect::<Vec<_>>());
        }
        write_yaml(root, "settings.yaml", &settings)
    })?
}

pub fn set_project(
    root: &Path,
    name: &str,
    rank: Option<usize>,
    matches: Option<Vec<String>>,
) -> Result<Vec<Value>> {
    if rank == Some(0) {
        return Err(ProjectError::value("rank starts at 1"));
    }
    let entries = entries(root)?;
    let current = entries
        .iter()
        .find(|entry| text(field(entry, "name")) == name)
        .cloned();
    let mut others = entries
        .iter()
        .filter(|entry| text(field(entry, "name")) != name)
        .cloned()
        .collect::<Vec<_>>();
    let position = rank
        .map(|rank| rank - 1)
        .or_else(|| {
            current
                .as_ref()
                .and_then(|entry| field(entry, "rank"))
                .and_then(Value::as_u64)
                .map(|rank| rank as usize - 1)
        })
        .unwrap_or(others.len())
        .min(others.len());
    let patterns = matches
        .or_else(|| {
            current
                .as_ref()
                .map(|entry| crate::strings(field(entry, "match")))
        })
        .unwrap_or_else(|| vec![name.to_owned()]);
    others.insert(position, json!({"name": name, "match": patterns}));
    write_entries(root, &others)?;
    self::entries(root)
}

pub fn remove(root: &Path, name: &str) -> Result<Vec<Value>> {
    let entries = entries(root)?;
    if !entries
        .iter()
        .any(|entry| text(field(entry, "name")) == name)
    {
        return Err(ProjectError::value("unknown project in project_priority"));
    }
    let rest = entries
        .into_iter()
        .filter(|entry| text(field(entry, "name")) != name)
        .collect::<Vec<_>>();
    write_entries(root, &rest)?;
    self::entries(root)
}

pub fn repo_of(id: &str, url: &str) -> String {
    for (value, pattern) in [
        (id, r"(?:^|:)pr:([\w.-]+/[\w.-]+)#\d+$"),
        (id, r"(?:^|:)git:([\w.-]+):[0-9a-f]+$"),
        (url, r"https?://[^/\s]*github[^/\s]*/([\w.-]+/[\w.-]+)"),
    ] {
        if let Some(found) = Regex::new(pattern)
            .ok()
            .and_then(|regex| regex.captures(value))
        {
            return found[1].to_owned();
        }
    }
    String::new()
}

pub fn ticket_projects(entries: &[Value]) -> BTreeSet<String> {
    let named = Regex::new(r"^([A-Z][A-Z0-9]+)-[\d*?!\[\]-]*$").expect("ticket project regex");
    let bare = Regex::new(r"^[A-Z][A-Z0-9]+$").expect("bare project regex");
    let patterns = entries
        .iter()
        .flat_map(|entry| crate::strings(field(entry, "match")))
        .collect::<Vec<_>>();
    let named_set = patterns
        .iter()
        .filter_map(|pattern| named.captures(pattern).map(|found| found[1].to_owned()))
        .collect::<BTreeSet<_>>();
    if named_set.is_empty() {
        return named_set;
    }
    named_set
        .into_iter()
        .chain(
            patterns
                .into_iter()
                .filter(|pattern| bare.is_match(pattern)),
        )
        .collect()
}

/// The project prefixes of the tracker links (`/browse/PROJ-1`) in `link`.
pub fn tracker_prefixes(link: &str) -> BTreeSet<String> {
    Regex::new(r"/browse/([A-Z][A-Z0-9]+)-\d+")
        .expect("tracker regex")
        .captures_iter(link)
        .filter(|found| {
            let end = found.get(0).expect("whole match").end();
            !link[end..].chars().next().is_some_and(python_word)
        })
        .map(|found| found[1].to_owned())
        .collect()
}

// Python's re word class includes alphanumerics and underscores, but not
// combining marks. Keep regex matching and boundary checks separate.
fn python_word(ch: char) -> bool {
    static WORD: std::sync::LazyLock<Regex> =
        std::sync::LazyLock::new(|| Regex::new(r"[\p{L}\p{N}_]").expect("Python word character"));
    WORD.is_match(ch.encode_utf8(&mut [0; 4]))
}

fn ticket_matches(
    value: &str,
    named: &BTreeSet<String>,
    linked: &BTreeSet<String>,
) -> Vec<(String, String)> {
    let ticket = Regex::new(r"([A-Z][A-Z0-9]+)-(\d+)").expect("ticket regex");
    ticket
        .captures_iter(value)
        .filter_map(|found| {
            let key = found.get(0)?;
            if value[..key.start()]
                .chars()
                .next_back()
                .is_some_and(python_word)
                || value[key.end()..].chars().next().is_some_and(python_word)
            {
                return None;
            }
            let prefix = found[1].to_owned();
            let accepted = if named.is_empty() {
                (!STANDARDS.contains(&prefix.as_str())
                    && prefix
                        .bytes()
                        .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit()))
                    || linked.contains(&prefix)
            } else {
                named.contains(&prefix) || linked.contains(&prefix)
            };
            accepted.then(|| (found[0].to_owned(), prefix))
        })
        .collect()
}

pub fn keys(title: &str, repo: &str, link: &str, project: &str, entries: &[Value]) -> Vec<String> {
    let mut out = Vec::new();
    if !repo.is_empty() {
        out.push(repo.to_owned());
        out.push(repo.rsplit('/').next().unwrap_or(repo).to_owned());
    }
    let named = ticket_projects(entries);
    let linked = tracker_prefixes(link);
    for value in [title, link] {
        for (key, prefix) in ticket_matches(value, &named, &linked) {
            out.push(key);
            out.push(prefix);
        }
    }
    out.extend(
        [project.to_owned(), title.to_owned()]
            .into_iter()
            .filter(|value| !value.is_empty()),
    );
    out.into_iter().map(|value| value.to_lowercase()).collect()
}

/// Compile the fnmatch syntax Python uses for configured priority keys.
fn compile_pattern(pattern: &str) -> std::result::Result<Regex, regex::Error> {
    use std::fmt::Write;

    let pattern: Vec<char> = pattern.to_lowercase().chars().collect();
    let mut regex = String::from(r"(?s:\A");
    let mut cursor = 0;
    while let Some(&ch) = pattern.get(cursor) {
        cursor += 1;
        match ch {
            '*' => {
                regex.push_str(".*");
                while pattern.get(cursor) == Some(&'*') {
                    cursor += 1;
                }
            }
            '?' => regex.push('.'),
            '[' => {
                let negated = pattern.get(cursor) == Some(&'!');
                let start = cursor + usize::from(negated);
                let search = start + usize::from(pattern.get(start) == Some(&']'));
                let close = pattern.get(search..).and_then(|tail| {
                    tail.iter()
                        .position(|&ch| ch == ']')
                        .map(|offset| search + offset)
                });
                let Some(close) = close else {
                    regex.push_str(r"\[");
                    continue;
                };
                let mut class = String::new();
                let mut at = start;
                while at < close {
                    let first = pattern[at];
                    if at + 2 < close && pattern[at + 1] == '-' {
                        let last = pattern[at + 2];
                        if first <= last {
                            write!(
                                &mut class,
                                r"\x{{{:x}}}-\x{{{:x}}}",
                                first as u32, last as u32
                            )
                            .expect("write to string");
                        }
                        at += 3;
                    } else {
                        write!(&mut class, r"\x{{{:x}}}", first as u32).expect("write to string");
                        at += 1;
                    }
                }
                cursor = close + 1;
                if class.is_empty() {
                    regex.push_str(if negated { "." } else { r"[\s&&\S]" });
                } else {
                    regex.push('[');
                    if negated {
                        regex.push('^');
                    }
                    regex.push_str(&class);
                    regex.push(']');
                }
            }
            literal => write!(&mut regex, r"\x{{{:x}}}", literal as u32).expect("write to string"),
        }
    }
    regex.push_str(r"\z)");
    Regex::new(&regex)
}

/// The native planner must use the whole ranking or hand it over.
pub fn patterns_supported(entries: &[Value]) -> bool {
    entries
        .iter()
        .flat_map(|entry| crate::strings(field(entry, "match")))
        .all(|pattern| compile_pattern(&pattern).is_ok())
}

pub fn matching(keys: &[String], entries: &[Value]) -> Option<Value> {
    for entry in entries {
        for pattern in crate::strings(field(entry, "match")) {
            if let Ok(pattern) = compile_pattern(&pattern) {
                if keys.iter().any(|key| pattern.is_match(key)) {
                    return Some(entry.clone());
                }
            }
        }
    }
    None
}

pub fn of_task(
    task: &Value,
    linked: &serde_json::Map<String, Value>,
    entries: &[Value],
) -> Option<Value> {
    let urls = crate::priorities::links(task)
        .into_iter()
        .map(|link| text(field(&link, "url")))
        .collect::<Vec<_>>();
    let repo = urls
        .iter()
        .find_map(|url| {
            let found = repo_of("", url);
            (!found.is_empty()).then_some(found)
        })
        .unwrap_or_default();
    let project = linked
        .get(&text(field(task, "id")))
        .map(|value| text(Some(value)))
        .unwrap_or_default();
    matching(
        &keys(
            &text(field(task, "title")),
            &repo,
            &urls.join(" "),
            &project,
            entries,
        ),
        entries,
    )
}

pub fn bonus(rank: usize, count: usize) -> f64 {
    if count > 0 && (1..=count).contains(&rank) {
        crate::python_round(BONUS * (count - rank + 1) as f64 / count as f64, 2)
    } else {
        0.0
    }
}

pub fn open_task_counts(
    tasks: &[Value],
    linked: &serde_json::Map<String, Value>,
    entries: &[Value],
) -> serde_json::Map<String, Value> {
    let mut counts = entries
        .iter()
        .map(|entry| (text(field(entry, "name")), json!(0)))
        .collect::<serde_json::Map<_, _>>();
    for task in tasks.iter().filter(|task| crate::priorities::is_open(task)) {
        if let Some(hit) = of_task(task, linked, entries) {
            let name = text(field(&hit, "name"));
            if let Some(count) = counts.get_mut(&name) {
                *count = json!(count.as_u64().unwrap_or(0) + 1);
            }
        }
    }
    counts
}

pub fn day_result_counts(
    rows: &[Value],
    evidence_urls: &serde_json::Map<String, Value>,
    entries: &[Value],
) -> serde_json::Map<String, Value> {
    let mut counts = entries
        .iter()
        .map(|entry| (text(field(entry, "name")), json!(0)))
        .collect::<serde_json::Map<_, _>>();
    for row in rows {
        let id = text(field(row, "id"));
        let url = evidence_urls
            .get(&id)
            .map(|value| text(Some(value)))
            .unwrap_or_default();
        let keys = keys(
            &text(field(row, "title")),
            &repo_of(&id, &url),
            &url,
            "",
            entries,
        );
        if let Some(hit) = matching(&keys, entries) {
            let name = text(field(&hit, "name"));
            if let Some(count) = counts.get_mut(&name) {
                *count = json!(count.as_u64().unwrap_or(0) + 1);
            }
        }
    }
    counts
}

pub fn summary(root: &Path) -> Result<Vec<Value>> {
    // Python's day-results reader creates its directory during this summary.
    std::fs::create_dir_all(root.join("day"))?;
    let entries = entries(root)?;
    let linked = crate::projects::task_projects(root)?;
    let tasks = crate::priorities::load(root)?;
    let counts = open_task_counts(&tasks, &linked, &entries);
    // Python ignores only evidence-link loading failures here. Daily-result
    // reads below remain strict, and differential write/privacy checks do not
    // use this fallback.
    let evidence = crate::read_jsonl(root, "work/evidence.jsonl").unwrap_or_default();
    let urls = evidence
        .iter()
        .map(|row| (text(field(row, "id")), json!(text(field(row, "url")))))
        .collect::<serde_json::Map<_, _>>();
    let results = crate::read_jsonl(
        root,
        &format!("day/{}.jsonl", crate::today().format("%Y-%m-%d")),
    )?;
    let today_counts = day_result_counts(&results, &urls, &entries);
    Ok(entries
        .into_iter()
        .map(|entry| {
            let name = text(field(&entry, "name"));
            let open = counts.get(&name).cloned().unwrap_or_else(|| json!(0));
            let today = today_counts.get(&name).cloned().unwrap_or_else(|| json!(0));
            let mut row = entry.as_object().expect("entry object").clone();
            row.insert("open_tasks".into(), open);
            row.insert("today".into(), today);
            Value::Object(row)
        })
        .collect())
}
