//! The `career_ops` readers that the CLI and the web server share.
use crate::stored::printable;
use careerbrew_policy::text::{is_space, split, splitlines, strip};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// `career_ops.report_id`: the number without its padding (`007` is `7`),
/// else the stripped text. None for text Python would strip, test or print
/// another way (anything but printable ASCII without quotes or backslashes,
/// so the `KeyError` text keeps its plain repr), or a number too long for
/// `int()` to read.
pub fn report_id(value: &str) -> Option<String> {
    if !printable(value) || value.contains(['\'', '"', '\\']) {
        return None;
    }
    let v = value.trim_matches(' ').trim_start_matches('#');
    Some(digits_id(v)?.unwrap_or_else(|| v.to_owned()))
}

/// `str(int(v))` for ASCII digits (`Some(Some(..))`), `Some(None)` for
/// other text, and None past Python's 4,300-digit `int()` limit.
pub fn digits_id(v: &str) -> Option<Option<String>> {
    if v.is_empty() || !v.bytes().all(|b| b.is_ascii_digit()) {
        return Some(None);
    }
    if v.len() > 4000 {
        return None;
    }
    let trimmed = v.trim_start_matches('0');
    Some(Some(
        if trimmed.is_empty() { "0" } else { trimmed }.to_owned(),
    ))
}

/// The company and role of one `_HEADS` pattern on one line, in the order Python's
/// backtracking finds it: `^#\s+(?:[^:\n—–]*:\s*)?(.+?)\s+SEP\s+(.+?)\s*$`.
/// A match can have an empty company after stripping whitespace.
pub fn head_company(line: &[char], sep: &[&[char]]) -> Option<(String, String)> {
    if line.first() != Some(&'#') {
        return None;
    }
    let run = |from: usize| line[from..].iter().take_while(|c| is_space(**c)).count();
    let lead = run(1);
    // `\s+` after `#`, greedy: the longest run first.
    for j in (2..=1 + lead).rev() {
        let mut starts = Vec::new();
        // The optional prefix, tried first: only the full run of
        // `[^:\n—–]` can be followed by `:`.
        let m = line[j..]
            .iter()
            .take_while(|c| !matches!(c, ':' | '\n' | '—' | '–'))
            .count();
        if line.get(j + m) == Some(&':') {
            let after = j + m + 1;
            for w in (0..=run(after)).rev() {
                starts.push(after + w);
            }
        }
        starts.push(j);
        for p in starts {
            // `(.+?)` lazy: the shortest company first.
            for q in p + 1..line.len() {
                let r = run(q);
                if r == 0 {
                    continue;
                }
                let s = q + r;
                for kind in sep {
                    let end = s + kind.len();
                    if line.get(s..end) == Some(*kind)
                        && line.get(end).is_some_and(|c| is_space(*c))
                        && line.len() > end + 1
                    {
                        let company: String = line[p..q].iter().collect();
                        let role: String = line[end..].iter().collect();
                        return Some((strip(&company).to_owned(), strip(&role).to_owned()));
                    }
                }
            }
        }
    }
    None
}

/// `_heading(line) groups, stripped`: the first `_HEADS` kind that matches.
pub fn heading(line: &[char]) -> Option<(String, String)> {
    let kinds: [&[&[char]]; 3] = [&[&['—'], &['–']], &[&['-', '-']], &[&['-']]];
    kinds.iter().find_map(|sep| head_company(line, sep))
}

/// True when Python's `str.splitlines`, `\s` and `strip` read `text` as this
/// port does: no line break but `\n`, no control character but tab, and no
/// whitespace outside ASCII space and tab.
pub fn report_text(text: &str) -> bool {
    text.chars().all(|c| {
        c == '\n'
            || c == '\t'
            || c == ' '
            || !(c.is_control() || c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c))
    })
}

/// `text` with each space of another width (no-break, thin, ideographic) as
/// an ASCII space: a person reads them as spaces.
pub(crate) fn plain_spaces(text: &str) -> String {
    text.chars()
        .map(|c| match c {
            '\u{a0}' | '\u{1680}' | '\u{2000}'..='\u{200a}' => ' ',
            '\u{202f}' | '\u{205f}' | '\u{3000}' => ' ',
            _ => c,
        })
        .collect()
}

/// Tracker rows, ledger columns, and job names can use the spaces that
/// Python and Rust both trim. Keep tabs and newlines as file delimiters.
pub(crate) fn application_text(text: &str) -> bool {
    text.chars().all(|c| {
        matches!(c, '\n' | '\t') || !(c.is_control() || matches!(c, '\u{2028}' | '\u{2029}'))
    })
}

#[derive(Clone)]
pub struct ReportFile {
    pub name: String,
    pub id: String,
    pub company: String,
    pub title: String,
    pub text: String,
}

// career_ops._score. Reject non-ASCII numerals we cannot classify.
fn score(text: &str) -> Option<Option<f64>> {
    let text: String = text
        .replace("**", "")
        .chars()
        .map(|c| match c {
            '０'..='９' => (b'0' + (c as u32 - '０' as u32) as u8) as char,
            '．' | ',' | '，' => '.',
            _ => c,
        })
        .collect();
    let Some((number, rest)) = text.trim().split_once('/') else {
        return Some(None);
    };
    // A prose prefix rules out a score before any Unicode number check.
    if !number.starts_with(char::is_numeric) {
        return Some(None);
    }
    let number = number.trim_end();
    let Some(rest) = rest.trim_start().strip_prefix('5') else {
        return Some(None);
    };
    if !number.is_ascii() || rest.chars().any(|c| !c.is_ascii() && c.is_numeric()) {
        return None;
    }
    if rest
        .strip_prefix('.')
        .unwrap_or(rest)
        .starts_with(|c: char| c.is_ascii_digit())
        || !number
            .split('.')
            .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
    {
        return Some(None);
    }
    Some(number.parse::<f64>().ok().filter(|v| *v <= 5.0))
}

impl ReportFile {
    /// The last score field in the report header, out of five.
    /// The outer None leaves unsupported numerals to Python.
    pub fn score(&self) -> Option<Option<f64>> {
        match self
            .text
            .lines()
            .take(40)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .find_map(|line| line.strip_prefix("**Score:**").filter(|s| !s.is_empty()))
        {
            Some(value) => score(value),
            None => Some(None),
        }
    }
}

/// One numbered entry in the applications table.
pub struct TrackerRow<'a> {
    pub num: String,
    pub date: &'a str,
    pub company: &'a str,
    pub status: &'a str,
    pub report: &'a str,
    score: &'a str,
}

impl TrackerRow<'_> {
    /// Read the raw score only when requested. Stage history uses no scores.
    pub fn score(&self) -> Option<Option<f64>> {
        score(self.score)
    }
}

/// Resolve the tracker columns by header, ignoring dividers and unnumbered rows.
pub fn tracker_rows(text: &str) -> Option<Vec<TrackerRow<'_>>> {
    let mut rows = Vec::new();
    let mut header = std::collections::BTreeMap::new();
    for line in splitlines(text)
        .into_iter()
        .map(strip)
        .filter(|s| s.starts_with('|'))
    {
        let cells: Vec<_> = line.trim_matches('|').split('|').map(strip).collect();
        if header.is_empty() {
            for (i, cell) in cells.iter().enumerate() {
                let mut name = cell.to_ascii_lowercase();
                if name == "#" {
                    name = "num".into()
                }
                if [
                    "num", "date", "company", "role", "score", "status", "report", "notes",
                ]
                .contains(&name.as_str())
                {
                    header.insert(name, i);
                }
            }
            continue;
        }
        let col = |name: &str| {
            header
                .get(name)
                .and_then(|&i| cells.get(i))
                .copied()
                .unwrap_or("")
        };
        let Some(num) = digits_id(col("num").trim_start_matches('#'))? else {
            continue;
        };
        rows.push(TrackerRow {
            num,
            date: col("date"),
            company: col("company"),
            status: col("status"),
            report: col("report"),
            score: col("score"),
        });
    }
    Some(rows)
}

/// The numbered reports with a company heading. A file that cannot be read is
/// left out: `report_files_listed` names it. None: the folder cannot be read.
pub fn report_files(root: &Path) -> Option<Vec<ReportFile>> {
    Some(report_files_listed(root)?.0)
}

/// `report_files`, and the names of the files it could not read.
pub fn report_files_listed(root: &Path) -> Option<(Vec<ReportFile>, Vec<String>)> {
    read_report_files(root, true)
}

/// The profession funnel reads headings with Python's line and space rules.
pub fn report_files_utf8(root: &Path) -> Option<Vec<ReportFile>> {
    Some(report_files_utf8_listed(root)?.0)
}

/// `report_files_utf8`, and the names of the files it could not read.
pub fn report_files_utf8_listed(root: &Path) -> Option<(Vec<ReportFile>, Vec<String>)> {
    read_report_files(root, false)
}

/// A report's text. None: not a file, a read error, and in `strict` mode not
/// UTF-8 or holding a control character or another line break.
fn report_body(entry: &std::fs::DirEntry, strict: bool) -> Option<String> {
    if !entry.file_type().ok()?.is_file() {
        return None;
    }
    let bytes = std::fs::read(entry.path()).ok()?;
    if !strict {
        return Some(String::from_utf8_lossy(&bytes).into_owned());
    }
    let text = String::from_utf8(bytes)
        .ok()?
        .replace("\r\n", "\n")
        .replace('\r', "\n");
    let text = plain_spaces(&text);
    report_text(&text).then_some(text)
}

fn read_report_files(root: &Path, strict: bool) -> Option<(Vec<ReportFile>, Vec<String>)> {
    let folder = root.join("career-ops").join("reports");
    let Ok(entries) = std::fs::read_dir(&folder) else {
        // A missing folder globs nothing; another error is not an empty list.
        return (!folder.exists() && !folder.is_symlink()).then(Default::default);
    };
    let (mut files, mut unread) = (Vec::new(), Vec::new());
    let mut entries = entries.collect::<Result<Vec<_>, _>>().ok()?;
    entries.sort_by_key(|entry| entry.file_name());
    for entry in entries {
        let name = entry.file_name().to_string_lossy().into_owned();
        if !name.to_ascii_lowercase().ends_with(".md") {
            continue;
        }
        // A control character in a name, or a `.MD` case variant.
        let odd = !name.ends_with(".md") || name.chars().any(char::is_control);
        if !strict && !name.ends_with(".md") {
            continue;
        }
        let body = (!(strict && odd) && entry.file_name().to_str().is_some())
            .then(|| report_body(&entry, strict))
            .flatten();
        let Some(text) = body else {
            unread.push(format!("career-ops/reports/{}", name.escape_debug()));
            continue;
        };
        let digits: String = name.chars().take_while(char::is_ascii_digit).collect();
        if digits.is_empty() || !name[digits.len()..].starts_with('-') {
            continue;
        }
        let Some(id) = digits_id(&digits).flatten() else {
            unread.push(format!("career-ops/reports/{}", name.escape_debug()));
            continue;
        };
        let found = splitlines(&text).into_iter().take(40).find_map(|line| {
            let chars: Vec<char> = line.chars().collect();
            heading(&chars).filter(|(company, _)| !company.is_empty())
        });
        if let Some((company, title)) = found {
            files.push(ReportFile {
                name,
                id,
                company,
                title,
                text,
            });
        }
    }
    Some((files, unread))
}

/// Guard the native tutor reader's permissive defaults for plugin items.
/// Python needs both keys before it can calculate mastery.
pub fn plugin_tutor_knowledge() -> Option<Vec<(String, PathBuf)>> {
    let plugins = careerbrew_setup::redaction::installed()?;
    let resources = careerbrew_setup::redaction::plugin_resources(&plugins, "knowledge")?;
    for (_, path) in &resources {
        if !matches!(
            path.extension().and_then(|ext| ext.to_str()),
            Some("yaml" | "yml")
        ) {
            continue;
        }
        let data = careerbrew_tutor::read_yaml_abs(path, serde_json::json!({})).ok()?;
        if data.is_null() {
            continue;
        }
        if let Some(items) = data.as_object()?.get("items") {
            for item in items.as_array()? {
                item.get("id")?.as_str()?;
                item.get("topic")?.as_str()?;
            }
        }
    }
    Some(resources)
}

/// Legal forms `strategy.company_key` drops from the end of a name.
pub const LEGAL: &[&str] = &[
    "inc",
    "incorporated",
    "llc",
    "ltd",
    "limited",
    "corp",
    "corporation",
    "co",
    "company",
    "gmbh",
    "ag",
    "sa",
    "plc",
    "bv",
    "oy",
    "ab",
    "pty",
];

/// `strategy.company_key`: case folded, spaces folded, and a
/// trailing legal form dropped ("Acme Inc." is "acme").
pub fn company_key(name: &str) -> String {
    // Python's `str.split` also splits on U+001C to U+001F.
    let spaced = name
        .split(|c: char| c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c))
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    let mut key = careerbrew_tutor::casefold(&spaced)
        .trim_end_matches('.')
        .to_owned();
    loop {
        let short = drop_legal(&key)
            .trim_end_matches([' ', ',', '.'])
            .to_string();
        if short.is_empty() || short == key {
            return key;
        }
        key = short;
    }
}

/// `_LEGAL.sub("", key)`: `[\s,]+(legal form)\.?$` removed once.
pub fn drop_legal(key: &str) -> &str {
    let bare = key.strip_suffix('.').unwrap_or(key);
    for form in LEGAL {
        if let Some(head) = bare.strip_suffix(form) {
            let kept = head.trim_end_matches([' ', ',']);
            if kept.len() < head.len() {
                return kept;
            }
        }
    }
    key
}

/// Career-ops prefers the tracker under data/ over the legacy path.
pub fn tracker_paths(root: &Path) -> [PathBuf; 2] {
    let dir = root.join("career-ops");
    [
        dir.join("data/applications.md"),
        dir.join("applications.md"),
    ]
}

/// One stage a tracker row reached (`career_ops.applications`).
pub struct TrackerStage {
    pub company: String,
    pub report: String,
    pub stage: String,
    pub at: String,
}

/// The tracker's rows, dated by the status ledger (`career_ops.applications`).
/// A report link takes precedence over the tracker company.
/// The strategy writer hands off files with unexpected control characters.
pub fn tracker_stages(root: &Path, reports: &[ReportFile]) -> Option<Vec<TrackerStage>> {
    read_tracker_stages(root, reports, |text| {
        application_text(&text.replace('\r', ""))
    })
}

/// Profession reports can use UTF-8 company names and ledger notes.
pub fn tracker_stages_utf8(root: &Path, reports: &[ReportFile]) -> Option<Vec<TrackerStage>> {
    read_tracker_stages(root, reports, |_| true)
}

/// The job funnel reads UTF-8 names and titles. A control character could
/// split a line another way in Python, so such a file is not read here.
pub fn tracker_stages_text(root: &Path, reports: &[ReportFile]) -> Option<Vec<TrackerStage>> {
    read_tracker_stages(root, reports, |text| {
        !text.chars().any(|c| {
            (c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
                || matches!(c, '\u{2028}' | '\u{2029}')
        })
    })
}

fn read_tracker_stages(
    root: &Path,
    reports: &[ReportFile],
    accepts_text: impl Fn(&str) -> bool,
) -> Option<Vec<TrackerStage>> {
    let Some(path) = tracker_paths(root).into_iter().find(|p| p.is_file()) else {
        return Some(Vec::new());
    };
    let ledger = path.with_file_name("status-log.tsv");
    let mut history = BTreeMap::<String, Vec<_>>::new();
    if ledger.is_file() {
        let text = std::fs::read_to_string(ledger).ok()?;
        if !accepts_text(&text) {
            return None;
        }
        for line in splitlines(&text) {
            let cols: Vec<_> = line.split('\t').collect();
            if cols.len() >= 4 {
                if let Some(id) = digits_id(strip(cols[0]))? {
                    history.entry(id).or_default().push((
                        strip(cols[1]).to_owned(),
                        stage(cols[2]),
                        stage(cols[3]),
                    ));
                }
            }
        }
    }
    let text = std::fs::read_to_string(path).ok()?;
    if !accepts_text(&text) {
        return None;
    }
    let mut apps = Vec::new();
    for row in tracker_rows(&text)? {
        let num = row.num;
        let Some(now) = stage(row.status) else {
            continue;
        };
        let events = history.entry(num.clone()).or_default();
        events.sort_by(|a, b| a.0.cmp(&b.0));
        if now == "withdrawn"
            && !events.is_empty()
            && !events.iter().any(|(_, from, to)| {
                [from, to]
                    .into_iter()
                    .any(|s| s.is_some_and(|s| s != "withdrawn"))
            })
        {
            continue;
        }
        let (id, company) = tracker_company(row.report, row.company, &num, reports)?;
        let mut push = |stage: &str, at: &str| {
            apps.push(TrackerStage {
                company: company.clone(),
                report: id.clone(),
                stage: stage.into(),
                at: at.into(),
            })
        };
        let mut last = None;
        let mut date = row.date;
        for (at, _, to) in events.iter() {
            date = date.max(at);
            if let Some(s) = to {
                push(s, at);
                last = *to
            }
        }
        if last != Some(now) {
            push(now, date)
        }
    }
    Some(apps)
}

fn stage(status: &str) -> Option<&'static str> {
    let words = split(&status.replace('*', "")).join(" ");
    match careerbrew_tutor::casefold(&words).as_str() {
        "applied" | "sent" | "aplicado" | "aplicada" | "enviada" => Some("applied"),
        "responded" | "assessment" | "respondido" | "respondida" | "contestada" | "screening"
        | "online assessment" | "online screening" => Some("screen"),
        "interview" | "entrevista" => Some("onsite"),
        "offer" | "hired" | "oferta" | "accepted" | "accept" | "contratado" | "contratada" => {
            Some("offer")
        }
        "rejected" | "rechazado" | "rechazada" => Some("rejected"),
        "discarded" | "descartado" | "descartada" | "lapsed" => Some("withdrawn"),
        _ => None,
    }
}

fn tracker_company(
    link: &str,
    company: &str,
    num: &str,
    reports: &[ReportFile],
) -> Option<(String, String)> {
    let target = link
        .split_once("](")
        .map(|(_, path)| path.trim_end_matches(')'))
        .or_else(|| link.contains("reports/").then_some(link));
    if let Some(path) = target {
        let name = path.rsplit('/').next()?.split(['?', '#']).next()?;
        if let Some(file) = reports.iter().find(|file| file.name == name) {
            return Some((file.id.clone(), file.company.clone()));
        }
    }
    let id = link_id(link)?;
    let unnamed = matches!(company, "" | "?");
    let fallback = || {
        if unnamed {
            format!("? #{num}")
        } else {
            company.to_owned()
        }
    };
    // The row number labels an unknown company. Only the report cell can identify a file.
    if id.is_empty() {
        return Some((id, fallback()));
    }
    let candidates: Vec<_> = reports.iter().filter(|r| r.id == id).collect();
    match candidates.as_slice() {
        [file] => Some((id, file.company.clone())),
        [_, _, ..] if unnamed => {
            let names = candidates
                .iter()
                .map(|file| file.name.as_str())
                .collect::<Vec<_>>()
                .join(", ");
            Some((String::new(), format!("ambiguous reports {names}")))
        }
        _ => Some((id, fallback())),
    }
}

fn link_id(link: &str) -> Option<String> {
    for (i, _) in link.char_indices() {
        for (prefix, end) in [("[#", ']'), ("[", ']'), ("reports/", '-')] {
            if let Some((digits, _)) = link[i..]
                .strip_prefix(prefix)
                .and_then(|s| s.split_once(end))
            {
                if let Some(id) = digits_id(digits)? {
                    return Some(id);
                }
            }
        }
    }
    Some(String::new())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reconcile_reply_aliases_count_as_a_screen() {
        assert_eq!(stage("respondida"), Some("screen"));
        assert_eq!(stage("Contestada"), Some("screen"));
        assert_eq!(stage("evaluado"), None);
    }

    /// Each line with the `_heading(line).group(1).strip()` Python 3.12
    /// printed for it (None: no `_HEADS` kind matches).
    #[test]
    fn headings_read_the_company_python_reads() {
        let cases: &[(&str, Option<&str>)] = &[
            ("# Evaluation: Acme — Staff Engineer", Some("Acme")),
            ("# Acme -- Staff", Some("Acme")),
            ("# Acme - Staff - Platform", Some("Acme")),
            ("# Acme — Staff Engineer - Platform", Some("Acme")),
            ("#   — x", Some("")),
            ("#    — x", Some("")),
            ("# A:B — C", Some("B")),
            ("# Evaluation: Acme—Role", None),
            ("# Acme —  ", Some("Acme")),
            ("# Acme —   ", Some("Acme")),
            ("#Acme — Role", None),
            ("# Evaluation: — Role x", Some("Evaluation:")),
            ("# a: b: c — d", Some("b: c")),
            ("# x:   — y", Some("")),
            ("#\tAcme\t–\tRole", Some("Acme")),
            ("# Acme Inc. -- Role -- Team", Some("Acme Inc.")),
            ("## Acme — Role", None),
            ("# Evaluation:  Acme  —  Role  ", Some("Acme")),
            ("# :  — y", Some("")),
            ("# Evaluation: Acme -  Role", Some("Acme")),
        ];
        for (line, want) in cases {
            let chars: Vec<char> = line.chars().collect();
            assert_eq!(heading(&chars).map(|h| h.0).as_deref(), *want, "{line:?}");
        }
    }

    #[test]
    fn report_ids_drop_padding_like_python() {
        for (value, want) in [
            (" 007 ", Some("7")),
            ("#12", Some("12")),
            ("000", Some("0")),
            ("ab", Some("ab")),
            (" #7", Some("7")),
            ("", Some("")),
            ("7'", None),
            ("٣", None),
        ] {
            assert_eq!(report_id(value).as_deref(), want, "{value:?}");
        }
        assert!(report_text("# A — B\n\tx\n") && !report_text("# A — B\r\n"));
        assert!(!report_text("a\u{a0}b") && !report_text("a\u{1c}b") && !report_text("a\u{2028}"));
    }

    #[test]
    fn report_links_give_the_python_id() {
        for (link, id) in [
            ("[12](reports/12-acme.md)", "12"),
            ("[#007](x)", "7"),
            ("see reports/045-x.md", "45"),
            ("[abc] [3]", "3"),
            ("none", ""),
            ("", ""),
        ] {
            assert_eq!(link_id(link).as_deref(), Some(id), "{link}");
        }
    }

    #[test]
    fn company_keys_match_python() {
        for (name, key) in [
            ("Acme Inc.", "acme"),
            ("acme, LLC", "acme"),
            ("Acme\u{1c}Inc", "acme"),
            ("Acme\u{1f}Co.", "acme"),
            ("Big  Co Co.", "big"),
            ("Inc", "inc"),
            (" AG ", "ag"),
            ("Acme\tGmbH", "acme"),
        ] {
            assert_eq!(company_key(name), key, "{name:?}");
        }
    }

    fn write(path: &Path, text: &str) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    // The ledger and the tracker only order their dates as text.
    #[test]
    fn the_tracker_and_its_ledger_give_the_python_rows() {
        let root = tempfile::tempdir().unwrap();
        let data = root.path().join("career-ops/data");
        write(
            &data.join("applications.md"),
            "| # | Date | Company | Role | Score | Status | Report |\n\
             |---|---|---|---|---|---|---|\n\
             | 1 | day-02 | Acme | Engineer | 4/5 | Interview | [1](reports/1-acme.md) |\n\
             | 002 | day-03 | ? | Engineer | 3/5 | **Applied** | |\n\
             | 3 | day-04 | Example Shop | Engineer | 3/5 | Discarded | |\n\
             | 4 | day-04 | Example Widgets | Engineer | 3/5 | Evaluated | |\n\
             | 5 | day-06 | Globex | Engineer | 3/5 | Rejected | [#5] |\n",
        );
        write(
            &data.join("status-log.tsv"),
            "1\tday-05\tApplied\tInterview\tmanual\t\n\
             3\tday-05\tEvaluated\tDiscarded\tmanual\t\n\
             5\tday-09\tResponded\tRejected\tmanual\t\n",
        );
        let rows: Vec<_> = tracker_stages(root.path(), &[])
            .unwrap()
            .into_iter()
            .map(|row| [row.company, row.report, row.stage, row.at])
            .collect();
        assert_eq!(
            rows,
            [
                ["Acme", "1", "onsite", "day-05"],
                ["? #2", "", "applied", "day-03"],
                ["Globex", "5", "rejected", "day-09"],
            ]
        );
    }

    #[test]
    fn the_tracker_and_its_ledger_read_utf8_and_keep_control_character_fallback() {
        let root = tempfile::tempdir().unwrap();
        let data = root.path().join("career-ops/data");
        let tracker = data.join("applications.md");
        let ledger = data.join("status-log.tsv");
        write(
            &tracker,
            "| # | Date | Company | Status |\r\n| 1 | 2026-12-01 | Société Exemple | Applied |\r\n",
        );
        let rows = tracker_stages(root.path(), &[]).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].company, "Société Exemple");
        assert_eq!(rows[0].stage, "applied");
        write(
            &ledger,
            "1\t2026-12-02\tApplied\tResponded\tmanual\tRéponse reçue\r\n",
        );
        let rows = tracker_stages(root.path(), &[]).unwrap();
        let actual: Vec<_> = rows
            .iter()
            .map(|row| [row.company.as_str(), row.stage.as_str(), row.at.as_str()])
            .collect();
        assert_eq!(
            actual,
            [
                ["Société Exemple", "screen", "2026-12-02"],
                ["Société Exemple", "applied", "2026-12-02"],
            ]
        );

        write(
            &ledger,
            "1\t2026-12-02\tApplied\tResponded\tmanual\tRéponse\u{0}reçue\n",
        );
        assert!(tracker_stages(root.path(), &[]).is_none());
    }
}
