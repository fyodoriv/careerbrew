//! `import.notion` without `--check` (issue 294): `notion_import.run(folder)`
//! and the three lines `cmd_import_notion` prints.
//!
//! The import writes the Library pages and their index, the jobs board, the
//! application log, the `notion` deck, the profile skills, the story bank,
//! the work evidence and the leak terms, then seals the bundle. Everything
//! here is worked out and checked before the first write; any shape this
//! port cannot prove Python reads and writes the same way refuses, and
//! Python runs the command:
//! - a bundle that neither reads nor names (`notion_bundle`), a map with a key twice anywhere, a
//!   nonfinite float, or a field of a type Python would print, strip or
//!   slug differently (titles, markdown, stages, names, people, tags);
//! - a date `_iso` reads that is not `YYYY-MM-DD` or
//!   `YYYY-MM-DDTHH:MM[:SS[.fff|.ffffff]]` with an optional `Z` or `±HH:MM`;
//! - a store file Python reads as another shape: a JSONL line with a line
//!   break `str.splitlines` sees and Rust does not, a row that is not a map,
//!   a profile, story bank or terms file `notion_import.run` would crash on;
//! - a Library folder entry `glob("*.md")` could match that is hidden, not a
//!   regular file, or differs only by letter case;
//! - a printed line that a sensitive term (old or added by this import)
//!   would redact.
//!
//! Once writes begin an I/O error ends the command without replaying it.
use super::{
    emit_fields, empty_doc, falsy, get, odd_space, ok, plain_map, print_terms, repo, text, Files,
};
use crate::Outcome;
use careerbrew_vault::canon::Canon;
use chrono::{NaiveDate, NaiveDateTime, NaiveTime};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

const KINDS: [&str; 7] = [
    "pages",
    "jobs",
    "flashcards",
    "plan",
    "skills",
    "stories",
    "past_job",
];
const PAGES: usize = 0;
const JOBS: usize = 1;
pub(super) const FLASHCARDS: usize = 2;
const PLAN: usize = 3;
const SKILLS: usize = 4;
const STORIES: usize = 5;
const PAST_JOB: usize = 6;

/// `notion_import.STAGE_MAP`.
const STAGE_MAP: &[(&str, Option<&str>)] = &[
    ("Not started", None),
    ("Resume stage", Some("applied")),
    ("No: Resume", Some("applied")),
    ("HR stage", Some("screen")),
    ("Quiz stage", Some("screen")),
    ("No: HR", Some("rejected")),
    ("No: Quiz", Some("rejected")),
    ("Onsite stage", Some("onsite")),
    ("No: Onsite", Some("rejected")),
    ("Negotiation stage", Some("offer")),
    ("No: Negotiation", Some("rejected")),
    ("Hired", Some("offer")),
];
const NO_ANSWER: &str =
    "No answer written in Notion yet. Say your answer out loud, then write it on the card.";
/// The Library index keys `_write_library` copies, before `file`.
const INDEX_KEYS: [&str; 7] = [
    "id",
    "title",
    "section",
    "path",
    "updated",
    "status",
    "truncated",
];
/// The jobs board keys copied from each job row, after `company` and `role`.
const BOARD_KEYS: [&str; 13] = [
    "stage",
    "want",
    "salary",
    "location",
    "remote",
    "url",
    "reason_no",
    "last_my_contact",
    "last_their_contact",
    "next_follow_up",
    "difficulty",
    "created",
    "markdown",
];

fn s(value: &str) -> Canon {
    Canon::Str(value.to_owned())
}

fn map(pairs: Vec<(&str, Canon)>) -> Canon {
    Canon::Map(pairs.into_iter().map(|(k, v)| (s(k), v)).collect())
}

/// `row.get(key)` as Python returns it (`None` for a missing key).
fn field(row: &Canon, key: &str) -> Canon {
    get(row, key).cloned().unwrap_or(Canon::Null)
}

/// A value Python's `json.dumps` and PyYAML's `safe_dump` write the way the
/// port writes it: no map with a key twice (Python keeps one), no
/// nonfinite float.
fn deep_ok(value: &Canon) -> bool {
    match value {
        Canon::Float(f) => f.is_finite(),
        Canon::List(items) => items.iter().all(deep_ok),
        Canon::Map(pairs) => {
            pairs
                .iter()
                .enumerate()
                .all(|(at, (k, _))| pairs[..at].iter().all(|(other, _)| other != k))
                && pairs.iter().all(|(k, v)| deep_ok(k) && deep_ok(v))
        }
        _ => true,
    }
}

/// `row.get(key) or ""` for text or nothing; None refuses any other type.
pub(super) fn opt_text<'a>(row: &'a Canon, key: &str) -> Option<&'a str> {
    match get(row, key) {
        None | Some(Canon::Null) => Some(""),
        Some(Canon::Str(value)) => Some(value),
        Some(_) => None,
    }
}

/// `str(value).strip()` is empty, for text with no character Python and
/// Rust strip differently.
fn blank(value: &str) -> Option<bool> {
    (!odd_space(value)).then(|| value.trim().is_empty())
}

/// `notion_import._slug`: casefold, runs of anything but `a-z0-9` as one
/// `-`, no `-` at either end, at most 60 characters, else `page`.
fn page_slug(value: &str) -> String {
    let mut out = String::new();
    let mut gap = false;
    for ch in careerbrew_tutor::casefold(value).chars() {
        if ch.is_ascii_lowercase() || ch.is_ascii_digit() {
            if gap {
                out.push('-');
            }
            gap = false;
            out.push(ch);
        } else {
            gap = true;
        }
    }
    // A leading run is never written, a trailing one is dropped by `gap`:
    // this is `.strip("-")`.
    let cut: String = out.trim_matches('-').chars().take(60).collect();
    if cut.is_empty() {
        "page".to_owned()
    } else {
        cut
    }
}

/// `str(value)` for the value of `s.get('years') or 0` in the skills page.
fn py_str(value: &Canon) -> Option<String> {
    if falsy(value) {
        return Some("0".to_owned());
    }
    match value {
        Canon::Str(text) => Some(text.clone()),
        Canon::Int(int) => Some(int.to_string()),
        Canon::Bool(true) => Some("True".to_owned()),
        Canon::Float(f) => py_float(*f),
        _ => None,
    }
}

/// Python's `repr(float)` where it equals Rust's shortest form (plus `.0`
/// for a whole number); None elsewhere (exponent forms).
fn py_float(f: f64) -> Option<String> {
    let size = f.abs();
    if !f.is_finite() || size >= 1e16 || (size != 0.0 && size < 1e-4) {
        return None;
    }
    if f.fract() == 0.0 {
        Some(format!("{f:.1}"))
    } else {
        Some(format!("{f}"))
    }
}

/// `_years_to_rating(years)` for the years this port reads like Python's
/// `float(years or 0)`.
fn rating(value: Option<&Canon>) -> Option<i64> {
    let years = match value {
        None => 0.0,
        Some(value) if falsy(value) => 0.0,
        Some(Canon::Bool(true)) => 1.0,
        Some(Canon::Int(int)) => int.to_string().parse::<i64>().ok()? as f64,
        Some(Canon::Float(f)) if f.is_finite() => *f,
        Some(Canon::Str(text)) => {
            let (whole, part) = text.split_once('.').unwrap_or((text, "0"));
            let digits = |t: &str| !t.is_empty() && t.bytes().all(|b| b.is_ascii_digit());
            if !digits(whole) || !digits(part) {
                return None;
            }
            text.parse::<f64>().ok()?
        }
        Some(_) => return None,
    };
    Some(if years < 1.0 {
        1
    } else if years < 2.0 {
        2
    } else if years < 4.0 {
        3
    } else if years < 7.0 {
        4
    } else {
        5
    })
}

/// `notion_import._iso(value)`: "" for a falsy value, else the UTC stamp
/// `datetime.fromisoformat` and `astimezone(UTC)` give. It is "" too for
/// text Python rejects: no four-digit year, under 7 bytes, a fifth byte that
/// opens no date form, or a month or day that does not exist.
/// None refuses a value outside the forms read here.
fn py_iso(value: Option<&Canon>) -> Option<String> {
    let value = match value {
        None => return Some(String::new()),
        Some(value) if falsy(value) => return Some(String::new()),
        // Every form `fromisoformat` reads starts with four ASCII digits.
        Some(Canon::Str(value)) if !value.bytes().take(4).all(|b| b.is_ascii_digit()) => {
            return Some(String::new())
        }
        // The shortest form is `2024W01`; after the year only `-`, `W` or a
        // digit opens a date.
        Some(Canon::Str(value))
            if value.len() < 7 || !matches!(value.as_bytes()[4], b'-' | b'W' | b'0'..=b'9') =>
        {
            return Some(String::new())
        }
        Some(Canon::Str(value)) if value.is_ascii() => value.replace('Z', "+00:00"),
        Some(_) => return None,
    };
    let (body, offset) = match value.len().checked_sub(6) {
        Some(at) if value.len() > 10 && matches!(value.as_bytes()[at], b'+' | b'-') => {
            (&value[..at], Some(&value[at..]))
        }
        _ => (value.as_str(), None),
    };
    let digits = |t: &str| t.bytes().all(|b| b.is_ascii_digit());
    let number = |t: &str| -> Option<u32> {
        if digits(t) {
            t.parse().ok()
        } else {
            None
        }
    };
    let bytes = body.as_bytes();
    if body.len() < 10 || bytes[4] != b'-' || bytes[7] != b'-' {
        return None;
    }
    let Some(date) = NaiveDate::from_ymd_opt(
        i32::try_from(number(&body[0..4])?).ok()?,
        number(&body[5..7])?,
        number(&body[8..10])?,
    ) else {
        return Some(String::new());
    };
    let time = match &body[10..] {
        "" if offset.is_none() => NaiveTime::MIN,
        "" => return None,
        rest => {
            let rest = rest.strip_prefix('T')?;
            let (clock, micros) = match rest.split_once('.') {
                None => (rest, 0),
                Some((clock, frac)) if clock.len() == 8 && digits(frac) => match frac.len() {
                    3 => (clock, number(frac)? * 1000),
                    6 => (clock, number(frac)?),
                    _ => return None,
                },
                Some(_) => return None,
            };
            let parts: Vec<&str> = clock.split(':').collect();
            if !matches!(parts.len(), 2 | 3) || parts.iter().any(|p| p.len() != 2) {
                return None;
            }
            let second = if parts.len() == 3 {
                number(parts[2])?
            } else {
                0
            };
            NaiveTime::from_hms_micro_opt(number(parts[0])?, number(parts[1])?, second, micros)?
        }
    };
    let mut minutes = 0i64;
    if let Some(offset) = offset {
        let ob = offset.as_bytes();
        if ob[3] != b':' {
            return None;
        }
        let hours = i64::from(number(&offset[1..3])?);
        let mins = i64::from(number(&offset[4..6])?);
        if hours > 23 || mins > 59 {
            return None;
        }
        minutes = (hours * 60 + mins) * if ob[0] == b'-' { -1 } else { 1 };
    }
    let utc = NaiveDateTime::new(date, time) - chrono::Duration::minutes(minutes);
    if !(1000..=9999).contains(&chrono::Datelike::year(&utc)) {
        return None;
    }
    Some(utc.format("%Y-%m-%dT%H:%M:%S+00:00").to_string())
}

/// The characters `str.splitlines` breaks on besides `\n`.
fn odd_break(ch: char) -> bool {
    matches!(
        ch,
        '\r' | '\u{b}'
            | '\u{c}'
            | '\u{1c}'
            | '\u{1d}'
            | '\u{1e}'
            | '\u{85}'
            | '\u{2028}'
            | '\u{2029}'
    )
}

/// `store.read_jsonl(path)` with the rows whose `origin` is not `notion`,
/// when every row is a map Python reads the same way.
fn jsonl_keep(files: &Files, relative: &str) -> Option<Vec<Canon>> {
    let path = files.root.join(relative);
    let raw = files
        .vault
        .store()
        .read_text(&path, None, false)
        .ok()?
        .unwrap_or_default();
    if raw.chars().any(odd_break) || odd_space(&raw) {
        return None;
    }
    let mut keep = Vec::new();
    for line in raw.split('\n') {
        if line.trim().is_empty() {
            continue;
        }
        let row = careerbrew_vault::json_yaml::json_read(line).ok()?;
        if !matches!(row, Canon::Map(_)) || !deep_ok(&row) {
            return None;
        }
        if !matches!(get(&row, "origin"), Some(Canon::Str(origin)) if origin == "notion") {
            keep.push(row);
        }
    }
    Some(keep)
}

fn jsonl_text(rows: &[Canon]) -> Option<String> {
    let mut out = String::new();
    for row in rows {
        out.push_str(&careerbrew_vault::json_yaml::json_line(row).ok()?);
    }
    Some(out)
}

/// One Library page as `_write_library` writes it.
struct Page {
    name: String,
    /// The whole id: two pages can share the short one in `name`.
    id: String,
    markdown: String,
    index: Canon,
}

/// A Library entry: `{k: e.get(k) for k in INDEX_KEYS} | {"file": name}`.
fn page(entry: &Canon) -> Option<Page> {
    let title = text(entry, "title")?;
    let whole = text(entry, "id")?;
    let id: String = whole.chars().take(8).collect();
    if id.contains(['/', '\0']) {
        return None;
    }
    let name = format!("{}-{id}.md", page_slug(title));
    if name.len() > 255 {
        return None;
    }
    let markdown = opt_text(entry, "markdown")?.to_owned();
    let mut pairs: Vec<(&str, Canon)> = INDEX_KEYS.iter().map(|k| (*k, field(entry, k))).collect();
    pairs.push(("file", s(&name)));
    Some(Page {
        name,
        id: whole.to_owned(),
        markdown,
        index: map(pairs),
    })
}

/// Give each of two pages that share a file name its whole id, so that neither
/// replaces the other. A name that one id holds stays as it was.
fn part_shared_names(pages: &mut [Page]) -> Option<()> {
    let mut owners: std::collections::BTreeMap<String, std::collections::BTreeSet<String>> =
        Default::default();
    for page in pages.iter() {
        let ids = owners.entry(page.name.to_lowercase()).or_default();
        ids.insert(page.id.clone());
    }
    for page in pages {
        let short: String = page.id.chars().take(8).collect();
        if owners[&page.name.to_lowercase()].len() < 2 || short == page.id {
            continue;
        }
        let stem = page.name.strip_suffix(&format!("-{short}.md"))?;
        let name = format!("{stem}-{}.md", page.id);
        if name.len() > 255 || name.contains(['/', '\0']) {
            return None;
        }
        page.index = with(&page.index, "file", s(&name));
        page.name = name;
    }
    Some(())
}

/// `{**row, key: value}`.
fn with(row: &Canon, key: &str, value: Canon) -> Canon {
    let Canon::Map(pairs) = row else {
        return row.clone();
    };
    let mut pairs = pairs.clone();
    match pairs
        .iter_mut()
        .find(|(k, _)| matches!(k, Canon::Str(k) if k == key))
    {
        Some((_, old)) => *old = value,
        None => pairs.push((s(key), value)),
    }
    Canon::Map(pairs)
}

/// The `*.md` files `folder.glob("*.md")` lists, when every entry that
/// could match reads the same way to Python and here.
fn old_pages(folder: &Path) -> Option<Vec<PathBuf>> {
    let mut out = Vec::new();
    let entries = match std::fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Some(out),
        Err(_) => return None,
    };
    for entry in entries {
        let entry = entry.ok()?;
        let name = entry.file_name().into_string().ok()?;
        if !name.to_lowercase().ends_with(".md") {
            continue;
        }
        if !name.ends_with(".md") || name.starts_with('.') || !entry.file_type().ok()?.is_file() {
            return None;
        }
        out.push(entry.path());
    }
    Some(out)
}

/// The final text of `profile.yaml` and the number of skills added, or
/// None. `Some((None, n))` leaves the file as it is.
fn profile(files: &Files, skills: &[Canon]) -> Option<(Option<String>, usize)> {
    let path = files.root.join("profile.yaml");
    let template = match std::fs::symlink_metadata(&path) {
        Ok(meta) if meta.is_file() => None,
        Ok(_) => return None,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            Some(std::fs::read_to_string(repo()?.join("profile/examples/profile.yaml")).ok()?)
        }
        Err(_) => return None,
    };
    let prof = match &template {
        Some(raw) => careerbrew_vault::json_yaml::yaml_read(raw).ok()?,
        None => files.yaml("profile.yaml")?,
    };
    let mut pairs = if empty_doc(&prof) {
        Vec::new()
    } else if plain_map(&prof) && deep_ok(&prof) {
        let Canon::Map(pairs) = prof else {
            return None;
        };
        pairs
    } else {
        return None;
    };
    let mut have_pairs = match get(&Canon::Map(pairs.clone()), "skills") {
        None => Vec::new(),
        Some(value) if falsy(value) => Vec::new(),
        Some(value @ Canon::Map(found)) if plain_map(value) => found.clone(),
        Some(_) => return None,
    };
    let have: BTreeSet<String> = have_pairs
        .iter()
        .filter_map(|(k, _)| match k {
            Canon::Str(k) => Some(careerbrew_tutor::casefold(k)),
            _ => None,
        })
        .collect();
    let mut added = 0;
    for skill in skills {
        let name = careerbrew_tutor::casefold(text(skill, "name")?);
        if have.contains(&name) {
            continue;
        }
        added += 1;
        let value = Canon::Int(rating(get(skill, "years"))?.into());
        match have_pairs
            .iter_mut()
            .find(|(k, _)| matches!(k, Canon::Str(k) if *k == name))
        {
            Some((_, old)) => *old = value,
            None => have_pairs.push((Canon::Str(name), value)),
        }
    }
    if added == 0 {
        return Some((template, 0));
    }
    let skills = Canon::Map(have_pairs);
    match pairs
        .iter_mut()
        .find(|(k, _)| matches!(k, Canon::Str(k) if k == "skills"))
    {
        Some((_, old)) => *old = skills,
        None => pairs.push((s("skills"), skills)),
    }
    Some((Some(crate::pyyaml::safe_dump(&Canon::Map(pairs))?), added))
}

/// `prep.stories()` without the stories an earlier import wrote.
fn kept_stories(files: &Files) -> Option<Vec<Canon>> {
    let doc = files.yaml("prep/stories.yaml")?;
    if empty_doc(&doc) {
        return Some(Vec::new());
    }
    if !plain_map(&doc) {
        return None;
    }
    let list = match get(&doc, "stories") {
        None => return Some(Vec::new()),
        Some(Canon::List(items)) => items,
        Some(_) => return None,
    };
    let mut keep = Vec::new();
    for story in list {
        if !matches!(story, Canon::Map(_)) || !deep_ok(story) {
            return None;
        }
        if !matches!(get(story, "origin"), Some(Canon::Str(origin)) if origin == "notion") {
            keep.push(story.clone());
        }
    }
    Some(keep)
}

/// Serves `import.notion` without `--check`; None refuses.
pub(super) fn run(files: &Files, folder: &Path, data: Vec<Vec<Canon>>) -> Option<Outcome> {
    if !data.iter().flatten().all(deep_ok) {
        return None;
    }
    let now = careerbrew_tutor::now().naive_utc();
    let today = now.format("%Y-%m-%d").to_string();
    let stamp = now.format("%Y-%m-%dT%H:%M:%S+00:00").to_string();

    // ---- Library ----
    let mut library = Vec::new();
    for p in &data[PAGES] {
        let section = match get(p, "section") {
            Some(value) if !falsy(value) => value.clone(),
            _ => s("career"),
        };
        library.push(page(&with(p, "section", section))?);
    }
    for p in &data[PLAN] {
        let goal = field(p, "goal");
        let markdown = field(p, "markdown");
        library.push(page(&map(vec![
            ("id", field(p, "id")),
            ("title", goal),
            ("section", s("plan")),
            ("status", field(p, "status")),
            ("markdown", markdown),
        ]))?);
    }
    for p in &data[PAST_JOB] {
        library.push(page(&with(p, "section", s("past-job")))?);
    }
    if !data[SKILLS].is_empty() {
        let mut lines = Vec::new();
        for skill in &data[SKILLS] {
            let name = text(skill, "name")?;
            let years = py_str(get(skill, "years").unwrap_or(&Canon::Null))?;
            let highlight = opt_text(skill, "highlight")?;
            if odd_space(highlight) {
                return None;
            }
            let line = format!("- **{name}**: {years} years. {highlight}");
            lines.push(line.trim_end().to_owned());
        }
        library.push(page(&map(vec![
            ("id", s("skills")),
            ("title", s("My skills")),
            ("section", s("career")),
            ("markdown", s(&lines.join("\n"))),
        ]))?);
    }
    for story in &data[STORIES] {
        library.push(page(&map(vec![
            ("id", field(story, "id")),
            ("title", field(story, "title")),
            ("section", s("story")),
            (
                "markdown",
                get(story, "markdown").cloned().unwrap_or_else(|| s("")),
            ),
        ]))?);
    }
    for job in &data[JOBS] {
        if blank(opt_text(job, "markdown")?)? {
            continue;
        }
        library.push(page(&map(vec![
            ("id", field(job, "id")),
            ("title", field(job, "title")),
            ("section", s("job")),
            ("status", field(job, "stage")),
            ("markdown", field(job, "markdown")),
        ]))?);
    }
    part_shared_names(&mut library)?;
    let library_dir = files.root.join("library/notion");
    let old = old_pages(&library_dir)?;

    // ---- jobs board and application log ----
    let mut board = Vec::new();
    let mut applications = Vec::new();
    let mut unmapped = BTreeSet::new();
    for job in &data[JOBS] {
        let title = text(job, "title")?;
        if odd_space(title) {
            return None;
        }
        let (company, role) = title.split_once(':').unwrap_or((title, ""));
        let (company, role) = (company.trim(), role.trim());
        let mut pairs = vec![
            ("id", field(job, "id")),
            ("company", s(company)),
            ("role", s(role)),
        ];
        pairs.extend(BOARD_KEYS.iter().map(|k| (*k, field(job, k))));
        board.push(map(pairs));
        // `str(j.get("stage"))`.
        let stage = match get(job, "stage") {
            None | Some(Canon::Null) => "None",
            Some(Canon::Str(stage)) => stage.as_str(),
            Some(_) => return None,
        };
        match STAGE_MAP.iter().find(|(name, _)| *name == stage) {
            None => {
                unmapped.insert(stage.to_owned());
            }
            Some((_, None)) => {}
            Some((_, Some(mapped))) => {
                let at = ["last_their_contact", "last_my_contact", "created"]
                    .iter()
                    .filter_map(|k| get(job, k))
                    .find(|value| !falsy(value));
                applications.push(map(vec![
                    ("company", s(company)),
                    ("tier", s("history")),
                    ("stage", s(mapped)),
                    ("at", s(&py_iso(at)?)),
                    ("origin", s("notion")),
                    ("notion_id", field(job, "id")),
                ]));
            }
        }
    }
    // Checked here so that nothing is written after a refusal; read again
    // under the lock at the save.
    let added_apps = applications.len();
    let mut apps_rows = jsonl_keep(files, "jobs/applications.jsonl")?;
    apps_rows.extend(applications.iter().cloned());
    jsonl_text(&apps_rows)?;

    // ---- the notion deck ----
    struct Correction {
        question: String,
        previous: String,
        answer: String,
        original: Option<String>,
        original_question: Option<String>,
    }
    let mut overrides: Vec<(String, Correction)> = match files.json("tutor/card-overrides.json")? {
        Canon::Null => Vec::new(),
        Canon::Map(pairs) => pairs
            .into_iter()
            .map(|(k, v)| {
                let Canon::Str(cid) = k else { return None };
                if !plain_map(&v) {
                    return None;
                }
                Some((
                    cid,
                    Correction {
                        question: opt_text(&v, "question")?.to_owned(),
                        previous: opt_text(&v, "previous")?.to_owned(),
                        answer: opt_text(&v, "answer")?.to_owned(),
                        original_question: match get(&v, "original_question") {
                            None => None,
                            Some(Canon::Str(s)) => Some(s.clone()),
                            _ => return None,
                        },
                        original: match get(&v, "original_answer") {
                            None => None,
                            Some(Canon::Str(s)) => Some(s.clone()),
                            _ => return None,
                        },
                    },
                ))
            })
            .collect::<Option<_>>()?,
        _ => return None,
    };
    let mut overrides_changed = false;
    let mut skipped = 0usize;
    let mut deck = Vec::new();
    for card in &data[FLASHCARDS] {
        let question = opt_text(card, "question")?;
        if blank(question)? {
            skipped += 1;
        }
        let answer = [opt_text(card, "answer")?, opt_text(card, "markdown")?]
            .into_iter()
            .find(|text| !text.is_empty())
            .unwrap_or(NO_ANSWER);
        let tags: Vec<String> = match get(card, "tags") {
            None | Some(Canon::Null) => Vec::new(),
            Some(Canon::List(items)) => items
                .iter()
                .map(|item| match item {
                    Canon::Str(tag) => Some(tag.clone()),
                    _ => None,
                })
                .collect::<Option<_>>()?,
            Some(_) => return None,
        };
        let markup = question;
        let question = careerbrew_tutor::notion::plain(markup);
        if odd_space(&question) {
            return None;
        }
        if odd_space(answer) {
            return None;
        }
        let mut answer = answer.trim().to_owned();
        if question.is_empty() || answer.is_empty() {
            continue;
        }
        let cid = format!("notion-{}", text(card, "id")?);
        if let Some(at) = overrides.iter().position(|(id, _)| id == &cid) {
            let Correction {
                question: fixed_q,
                previous,
                answer: fixed,
                original,
                original_question,
            } = &mut overrides[at].1;
            let fixed_q = original_question.as_mut().unwrap_or(fixed_q);
            let previous = original.as_ref().unwrap_or(previous);
            if (*fixed_q == question
                || *fixed_q == careerbrew_tutor::notion::previous_spelling(markup))
                && (answer == *previous || answer == *fixed)
            {
                answer.clone_from(fixed);
                if *fixed_q != question {
                    fixed_q.clone_from(&question);
                    overrides_changed = true;
                }
            } else {
                overrides.remove(at);
                overrides_changed = true;
            }
        }
        let topic = careerbrew_tutor::casefold(tags.first().map_or("general", String::as_str));
        deck.push(map(vec![
            ("id", s(&cid)),
            ("question", s(&question)),
            ("answer", s(&answer)),
            ("topic", Canon::Str(topic)),
            (
                "tags",
                Canon::List(tags.into_iter().map(Canon::Str).collect()),
            ),
            ("source", s("notion")),
        ]));
    }
    let n_cards = deck.len();
    let deck_text = crate::pyyaml::safe_dump(&map(vec![("cards", Canon::List(deck))]))?;

    // ---- profile skills ----
    let (_, skills_added) = profile(files, &data[SKILLS])?;

    // ---- story bank ----
    let mut notion_stories = Vec::new();
    for story in &data[STORIES] {
        let competencies = match get(story, "tags").filter(|tags| !falsy(tags)) {
            Some(tags) => crate::steps::rust19::stored_story_competencies(Some(tags))?,
            None => vec!["behavioral".into()],
        };
        notion_stories.push(map(vec![
            ("id", s(&format!("notion-{}", text(story, "id")?))),
            ("title", field(story, "title")),
            (
                "competencies",
                Canon::List(competencies.into_iter().map(Canon::Str).collect()),
            ),
            (
                "situation",
                get(story, "markdown").cloned().unwrap_or_else(|| s("")),
            ),
            ("action", s("")),
            ("result", s("")),
            ("added", s(&today)),
            ("origin", s("notion")),
        ]));
    }
    let bank = |new: Vec<Canon>| {
        let mut stories = kept_stories(files)?;
        stories.extend(new);
        crate::pyyaml::safe_dump(&map(vec![("stories", Canon::List(stories))]))
    };
    bank(notion_stories.clone())?;

    // ---- work evidence and leak terms ----
    let mut evidence = jsonl_keep(files, "work/evidence.jsonl")?;
    let kept = evidence.len();
    let mut people = BTreeSet::new();
    for p in &data[PAST_JOB] {
        let person = opt_text(p, "person")?;
        let employer = opt_text(p, "employer")?;
        let at = py_iso(get(p, "updated"))?;
        evidence.push(map(vec![
            ("id", s(&format!("notion:{}", text(p, "id")?))),
            ("kind", s("note")),
            (
                "title",
                s(&format!(
                    "1:1 notes with {} ({})",
                    if person.is_empty() {
                        "a report"
                    } else {
                        person
                    },
                    if employer.is_empty() {
                        "past job"
                    } else {
                        employer
                    }
                )),
            ),
            ("impact", s("")),
            ("at", s(if at.is_empty() { &stamp } else { &at })),
            ("tags", Canon::List(vec![s("leadership"), s("mentoring")])),
            ("origin", s("notion")),
        ]));
        people.extend([person, employer].into_iter().filter(|v| !v.is_empty()));
    }
    jsonl_text(&evidence)?; // Refuse before the first write.
    let notion_rows = evidence.split_off(kept);
    let terms_path = files.root.join("sensitive-terms.txt");
    let old_terms = files
        .vault
        .store()
        .read_text(&terms_path, None, false)
        .ok()?
        .unwrap_or_default();
    if old_terms.chars().any(odd_break) {
        return None;
    }
    let existing: Vec<&str> = old_terms.split_terminator('\n').collect();
    let new_terms: Vec<String> = people
        .into_iter()
        .filter(|term| !existing.contains(term))
        .map(str::to_owned)
        .collect();

    // ---- what `cmd_import_notion` prints ----
    let counts: Vec<String> = KINDS
        .iter()
        .zip(&data)
        .map(|(kind, rows)| format!("{kind} {}", rows.len()))
        .collect();
    let mut lines = vec![format!("imported from notion: {}", counts.join(", "))];
    if !unmapped.is_empty() {
        let names: Vec<String> = unmapped.into_iter().collect();
        lines.push(format!(
            "warning: job stages with no application-log mapping (board only): {}",
            names.join(", ")
        ));
    }
    lines.push(format!(
        "cards in the notion deck: {n_cards} (blank cards skipped: {skipped}); applications logged: {added_apps}; skills added: {skills_added}; leak terms added: {}",
        new_terms.len()
    ));
    // `say` redacts with the terms after the import: the old terms plus the
    // new ones cover them, so a line none of these match prints as is.
    let mut terms = print_terms(files)?;
    terms.extend(new_terms.iter().cloned());
    if lines
        .iter()
        .any(|line| careerbrew_policy::redact(line, &terms) != *line)
    {
        return None;
    }

    // Python seals the source bundle after import. Resolve the targets
    // and open existing sealed pages before replacing any of them.
    let store = files.vault.store();
    let mut targets = Vec::new();
    if store.encryption_enabled() {
        for entry in std::fs::read_dir(folder).ok()? {
            let entry = entry.ok()?;
            if entry.file_type().ok()?.is_symlink() {
                return None;
            }
            targets.push(entry.path());
        }
        targets.sort();
        for page in &old {
            store.read_bytes(page, false).ok()?;
        }
        for file in [
            "library/notion/index.json",
            "jobs/notion-board.json",
            "tutor/decks/notion.yaml",
        ] {
            store.read_bytes(&files.root.join(file), false).ok()?;
        }
        store.prepare_write_key().ok()?;
    }

    // A refusal after deleting a page would run the import a second time.
    let write = || -> Option<()> {
        std::fs::create_dir_all(&library_dir).ok()?;
        for path in old {
            std::fs::remove_file(path).ok()?;
        }
        let mut index = Vec::new();
        for page in library {
            store
                .write_text(&library_dir.join(&page.name), &page.markdown)
                .ok()?;
            index.push(page.index);
        }
        store
            .write_json(&library_dir.join("index.json"), &Canon::List(index))
            .ok()?;
        std::fs::create_dir_all(files.root.join("jobs")).ok()?;
        store
            .write_json(
                &files.root.join("jobs/notion-board.json"),
                &Canon::List(board),
            )
            .ok()?;
        // The lock that `jobs log` appends under (#3142).
        let apps_path = files.root.join("jobs/applications.jsonl");
        careerbrew_vault::lock::with_lock(&apps_path, || {
            let mut rows = jsonl_keep(files, "jobs/applications.jsonl")?;
            rows.extend(applications);
            store.write_text(&apps_path, &jsonl_text(&rows)?).ok()
        })
        .ok()??;
        std::fs::create_dir_all(files.root.join("tutor/decks")).ok()?;
        store
            .write_text(&files.root.join("tutor/decks/notion.yaml"), &deck_text)
            .ok()?;
        if overrides_changed {
            let pairs = overrides
                .into_iter()
                .map(|(cid, correction)| {
                    let mut fields = vec![
                        ("question", s(&correction.question)),
                        ("previous", s(&correction.previous)),
                        ("answer", s(&correction.answer)),
                    ];
                    if let Some(original) = correction.original {
                        fields.push(("original_answer", s(&original)));
                    }
                    if let Some(question) = correction.original_question {
                        fields.push(("original_question", s(&question)));
                    }
                    (s(&cid), map(fields))
                })
                .collect();
            store
                .write_json(
                    &files.root.join("tutor/card-overrides.json"),
                    &Canon::Map(pairs),
                )
                .ok()?;
        }
        // The profile, the stories and the work notes have other writers: each is read
        // again and saved under their lock, one lock at a time (#3142).
        careerbrew_vault::lock::with_exact_lock(&files.root.join(".profile-set.lock"), || {
            if let (Some(text), _) = profile(files, &data[SKILLS])? {
                store
                    .write_text(&files.root.join("profile.yaml"), &text)
                    .ok()?;
            }
            Some(())
        })
        .ok()??;
        std::fs::create_dir_all(files.root.join("prep")).ok()?;
        let stories_path = files.root.join("prep/stories.yaml");
        {
            // The `prep/` lock that `prep story` takes.
            let _prep = careerbrew_vault::lock::acquire_parent(&stories_path).ok()?;
            store
                .write_text(&stories_path, &bank(notion_stories)?)
                .ok()?;
        }
        std::fs::create_dir_all(files.root.join("work")).ok()?;
        let evidence_path = files.root.join("work/evidence.jsonl");
        careerbrew_vault::lock::with_lock(&evidence_path, || {
            let mut rows = jsonl_keep(files, "work/evidence.jsonl")?;
            rows.extend(notion_rows);
            store.write_text(&evidence_path, &jsonl_text(&rows)?).ok()
        })
        .ok()??;
        if !new_terms.is_empty() {
            let mut all: Vec<&str> = existing;
            all.extend(new_terms.iter().map(String::as_str));
            store
                .write_text(&terms_path, &format!("{}\n", all.join("\n")))
                .ok()?;
        }
        careerbrew_vault::bulk::seal_files(&store, &targets).ok()?;
        Some(())
    };
    if write().is_none() {
        return ok("error: could not save the import bundle\n".to_owned(), 2);
    }
    let items: usize = data.iter().map(Vec::len).sum();
    emit_fields(
        &files.root,
        "notion.import",
        vec![
            (s("status"), s("ok")),
            (s("items"), Canon::Int(items.into())),
        ],
    );
    let mut out = lines.join("\n");
    out.push('\n');
    ok(out, 0)
}
