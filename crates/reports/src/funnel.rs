//! career-ops as the funnel metrics read it: the report headings, the
//! markdown tracker with its status ledger, the practice pass rate and the
//! score separation of `calibrate.mjs`. None means Python has to answer.

use crate::review::{get, round, str_of, Num, Pairs, Reader};
use careerbrew_vault::canon::Canon;
use serde_json::Value;
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const CALIBRATE_TIMEOUT: Duration = Duration::from_secs(30);

/// One stage a tracker row reached (`career_ops.applications`).
pub struct TrackerRow {
    pub company: String,
    pub report: String,
    pub stage: String,
    pub at: String,
}

/// Career-ops prefers the tracker under data/ over the legacy path.
pub fn tracker_paths(root: &Path) -> [PathBuf; 2] {
    let dir = root.join("career-ops");
    [
        dir.join("data/applications.md"),
        dir.join("applications.md"),
    ]
}

/// The tracker's rows, dated by the status ledger. `names` are the reports'
/// (id, company) pairs.
pub fn tracker_rows(root: &Path, names: &[(String, String)]) -> Option<Vec<TrackerRow>> {
    let Some(path) = tracker_paths(root).into_iter().find(|p| p.is_file()) else {
        return Some(Vec::new());
    };
    let ledger = path.with_file_name("status-log.tsv");
    let mut history = BTreeMap::<String, Vec<_>>::new();
    if ledger.is_file() {
        let text = std::fs::read_to_string(ledger).ok()?;
        if !text.is_ascii() || !report_text(&text) {
            return None;
        }
        for line in text.lines() {
            let cols: Vec<_> = line.split('\t').collect();
            if cols.len() >= 4 {
                if let Some(id) = digits_id(cols[0].trim())? {
                    history.entry(id).or_default().push((
                        cols[1].trim().to_owned(),
                        stage(cols[2]),
                        stage(cols[3]),
                    ));
                }
            }
        }
    }
    let text = std::fs::read_to_string(path).ok()?;
    if !text.is_ascii() || !report_text(&text) {
        return None;
    }
    let mut apps = Vec::new();
    let mut header = BTreeMap::new();
    for line in text.lines().map(str::trim).filter(|s| s.starts_with('|')) {
        let cells: Vec<_> = line.trim_matches('|').split('|').map(str::trim).collect();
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
        let Some(now) = stage(col("status")) else {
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
        let id = link_id(col("report"))?;
        let company = match names.iter().rev().find(|(report, _)| *report == id) {
            Some((_, company)) => company.clone(),
            None if matches!(col("company"), "" | "?") => format!("? #{num}"),
            None => col("company").to_owned(),
        };
        let mut push = |stage: &str, at: &str| {
            apps.push(TrackerRow {
                company: company.clone(),
                report: id.clone(),
                stage: stage.into(),
                at: at.into(),
            })
        };
        let mut last = None;
        let mut date = col("date");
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
    match status
        .replace('*', "")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_ascii_lowercase()
        .as_str()
    {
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

/// Python's `\s` on the lines this port reads: other whitespace refuses
/// the whole report folder first (`report_text`).
fn ws(c: char) -> bool {
    c == ' ' || c == '\t'
}

/// The company and role of one `_HEADS` pattern on one line, in the order Python's
/// backtracking finds it: `^#\s+(?:[^:\n—–]*:\s*)?(.+?)\s+SEP\s+(.+?)\s*$`.
/// A match can have an empty company after stripping whitespace.
fn head_company(line: &[char], sep: &[&[char]]) -> Option<(String, String)> {
    if line.first() != Some(&'#') {
        return None;
    }
    let run = |from: usize| line[from..].iter().take_while(|c| ws(**c)).count();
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
                        && line.get(end).is_some_and(|c| ws(*c))
                        && line.len() > end + 1
                    {
                        let company: String = line[p..q].iter().collect();
                        let role: String = line[end..].iter().collect();
                        return Some((
                            company.trim_matches(ws).to_owned(),
                            role.trim_matches(ws).to_owned(),
                        ));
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

pub struct ReportFile {
    pub name: String,
    pub id: String,
    pub company: String,
    pub title: String,
    pub text: String,
}

/// The inputs of `career_ops.reports()`: every `reports/*.md` file named
/// `{digits}-…` whose first 40 lines hold a heading with a company. None
/// where Python would crash (a `*.md` entry that is no plain file, or a
/// read error) or might read the file another way (not UTF-8, another line
/// break or whitespace, a name outside ASCII or a `.MD` case variant).
pub fn report_files(root: &Path) -> Option<Vec<ReportFile>> {
    let folder = root.join("career-ops").join("reports");
    let Ok(entries) = std::fs::read_dir(&folder) else {
        // A missing folder globs nothing; another error stays Python.
        return (!folder.exists() && !folder.is_symlink()).then(Vec::new);
    };
    let mut files = Vec::new();
    let mut entries = entries.collect::<Result<Vec<_>, _>>().ok()?;
    entries.sort_by_key(|entry| entry.file_name());
    for entry in entries {
        let name = entry.file_name().into_string().ok()?;
        if !name.is_ascii() || name.chars().any(char::is_control) {
            return None;
        }
        if !name.ends_with(".md") {
            if name.to_ascii_lowercase().ends_with(".md") {
                return None;
            }
            continue;
        }
        if !entry.file_type().ok()?.is_file() {
            return None;
        }
        let text = String::from_utf8(std::fs::read(entry.path()).ok()?).ok()?;
        if !report_text(&text) {
            return None;
        }
        let digits: String = name.chars().take_while(char::is_ascii_digit).collect();
        if digits.is_empty() || !name[digits.len()..].starts_with('-') {
            continue;
        }
        let id = digits_id(&digits)??;
        let found = text.lines().take(40).find_map(|line| {
            let chars: Vec<char> = line.chars().collect();
            heading(&chars).filter(|(company, _)| !company.is_empty())
        });
        if let Some((company, title)) = found {
            files.push(ReportFile {
                name,
                id,
                company,
                title,
                text: text.lines().take(40).collect::<Vec<_>>().join("\n"),
            });
        }
    }
    Some(files)
}

/// Legal forms `strategy.company_key` drops from the end of a name.
const LEGAL: &[&str] = &[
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

/// `strategy.company_key` for an ASCII name: lowercased, spaces folded, a
/// trailing legal form dropped ("Acme Inc." is "acme").
pub fn company_key(name: &str) -> String {
    // Python's `str.split` also splits on U+001C to U+001F.
    let mut key = name
        .split(|c: char| c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c))
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
        .to_ascii_lowercase()
        .trim_end_matches('.')
        .to_string();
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
fn drop_legal(key: &str) -> &str {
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

/// `strategy._interviewed`: a screen or a later stage, or a `rejected` row
/// from the Notion import (issue 835).
fn interviewed(row: &Pairs, stage: &str) -> bool {
    matches!(stage, "screen" | "onsite" | "offer")
        || (stage == "rejected"
            && matches!(get(row, "origin"), Some(Canon::Str(origin)) if origin == "notion"))
}

/// `strategy._sets_tier`: a newer row sets its company's tier when it has
/// one, and a Notion import's `history` row never replaces a tier the owner
/// chose (issue 838).
fn sets_tier(tier: &str, held: &str) -> bool {
    !tier.is_empty() && (tier != "history" || held.is_empty() || held == "history")
}

/// `strategy.pass_rates()["practice"]`, None when no loop. A company
/// rejected or withdrawn before any interview is no loop (issue 835). Rows
/// count in date order, not file order (issue 838), and join by
/// `company_key`, so `Acme` and `acme Inc.` are one company (issue 875).
pub fn practice_pass_rate(rows: &[Pairs]) -> Option<Option<Num>> {
    let mut dated: Vec<(&str, &Pairs)> = Vec::new();
    for row in rows {
        let at = match get(row, "at") {
            None | Some(Canon::Null) => "",
            Some(Canon::Str(at)) => at.as_str(),
            Some(_) => return None,
        };
        dated.push((at, row));
    }
    dated.sort_by(|a, b| a.0.cmp(b.0)); // stable, like Python's `sorted`
    let mut latest: Vec<(String, String, Vec<String>, bool)> = Vec::new();
    for (_, row) in dated {
        // `strategy.company_key` joins every spelling of a company (issue
        // 875); Python casefolds a non-ASCII name, so that run is refused.
        let company = str_of(row, "company")?;
        if !company.is_ascii() {
            return None;
        }
        let company = company_key(company);
        let stage = str_of(row, "stage")?.to_owned();
        let tier = match get(row, "tier") {
            Some(Canon::Null) => String::new(),
            _ => str_of(row, "tier")?.to_owned(),
        };
        let looped = interviewed(row, &stage);
        match latest.iter_mut().find(|(c, _, _, _)| *c == company) {
            Some(slot) => {
                if sets_tier(&tier, &slot.1) {
                    slot.1 = tier;
                }
                slot.2.push(stage);
                slot.3 |= looped;
            }
            None => latest.push((company, tier, vec![stage], looped)),
        }
    }
    let comps: Vec<_> = latest
        .iter()
        .filter(|(_, tier, _, looped)| tier == "practice" && *looped)
        .collect();
    let passed = comps
        .iter()
        .filter(|(_, _, reached, _)| reached.iter().any(|s| s == "onsite" || s == "offer"))
        .count();
    Some((!comps.is_empty()).then(|| Num::Float(round(passed as f64 / comps.len() as f64, 3))))
}

/// The logged applications and the tracker's rows (`strategy.application_rows`).
pub fn application_rows(r: &Reader) -> Option<Vec<Pairs>> {
    let mut rows = r.rows(&r.path("jobs/applications.jsonl"))?;
    if !tracker_paths(&r.root).iter().any(|path| path.is_file()) {
        return Some(rows);
    }
    let names: Vec<_> = report_files(&r.root)?
        .into_iter()
        .map(|file| (file.id, file.company))
        .collect();
    let tracked = tracker_rows(&r.root, &names)?;
    if tracked.is_empty() {
        return Some(rows);
    }
    let picks = r.json(&r.path("jobs/chosen.json"), Canon::Map(Vec::new()))?;
    let picks = crate::review::or_empty_map(picks)?;
    for row in tracked {
        let text = |value: String| Canon::Str(value);
        rows.push(vec![
            (text("company".into()), text(row.company)),
            (
                text("tier".into()),
                get(&picks, &row.report).cloned().unwrap_or(Canon::Null),
            ),
            (text("stage".into()), text(row.stage)),
            (text("at".into()), text(row.at)),
        ]);
    }
    Some(rows)
}

/// Reads one environment variable.
type Env<'a> = &'a dyn Fn(&str) -> Option<OsString>;

/// `career_ops.home()`: where the pinned release's code lives. Some(None) is
/// Python's `CareerOpsError`: the manifest has no `features:` map.
fn career_ops_home(repo: &Path, var: Env) -> Option<Option<PathBuf>> {
    let user = var("HOME").map(PathBuf::from)?;
    if let Some(named) = var("CAREERBREW_CAREER_OPS_DIR")
        .and_then(|named| named.into_string().ok())
        .filter(|named| !named.is_empty())
    {
        if named.starts_with('~') && named != "~" && !named.starts_with("~/") {
            return None;
        }
        return Some(Some(match named.strip_prefix('~') {
            Some(rest) => user.join(rest.trim_start_matches('/')),
            None => PathBuf::from(named),
        }));
    }
    let text = std::fs::read_to_string(repo.join("config/career-ops.yaml")).ok()?;
    let manifest = careerbrew_vault::json_yaml::yaml_read(&text).ok()?;
    if !matches!(manifest, Canon::Map(_)) {
        return Some(None);
    }
    let manifest = crate::review::plain_map(&manifest)?;
    if !matches!(get(manifest, "features"), Some(Canon::Map(_))) {
        return Some(None);
    }
    let tag = str_of(manifest, "tag")?;
    let commit: String = str_of(manifest, "commit")?.chars().take(12).collect();
    let base = var("XDG_DATA_HOME")
        .filter(|base| !base.is_empty())
        .map_or_else(|| user.join(".local/share"), PathBuf::from);
    Some(Some(
        base.join(format!("careerbrew/career-ops/{tag}-{commit}")),
    ))
}

/// `calibrate.mjs --json` on the data root. Ok(None) is Python's None: no
/// data, no install, no Node, a failed run or one over 30 seconds.
fn calibrate(root: &Path, repo: &Path, var: Env) -> Option<Option<Value>> {
    let data = root.join("career-ops");
    if !data.is_dir() {
        return Some(None);
    }
    let Some(home) = career_ops_home(repo, var)? else {
        return Some(None);
    };
    if !home.join("calibrate.mjs").is_file() {
        return Some(None);
    }
    let child = Command::new("node")
        .args(["calibrate.mjs", "--json"])
        .current_dir(&home)
        .env("CAREER_OPS_ROOT", &data)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn();
    let Ok(mut child) = child else {
        return Some(None);
    };
    let mut pipe = child.stdout.take()?;
    // Read while waiting: a full pipe would otherwise block the child.
    let reader = std::thread::spawn(move || {
        let mut out = Vec::new();
        pipe.read_to_end(&mut out).map(|_| out)
    });
    let deadline = Instant::now() + CALIBRATE_TIMEOUT;
    let status = loop {
        if let Some(status) = child.try_wait().ok()? {
            break status;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Some(None);
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    let out = reader.join().ok()?.ok()?;
    if !status.success() {
        return Some(None);
    }
    // Python crashes on other bytes than UTF-8: refuse them.
    let text = std::str::from_utf8(&out).ok()?;
    // Only an object counts, so any other first character is Python's None.
    if !text
        .trim_start_matches([' ', '\t', '\n', '\r'])
        .starts_with('{')
    {
        return Some(None);
    }
    // Python reads `NaN` and lone surrogates, serde does not: refuse those.
    Some(Some(serde_json::from_str(text).ok()?))
}

/// Python truthiness of a JSON value.
pub(crate) fn truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(flag) => *flag,
        Value::Number(n) => n.as_f64() != Some(0.0),
        Value::String(text) => !text.is_empty(),
        Value::Array(items) => !items.is_empty(),
        Value::Object(map) => !map.is_empty(),
    }
}

/// `career_ops.score_separation`: the interview rate of the highest rated
/// score band minus the lowest.
fn separation(result: &Value) -> Option<Option<Num>> {
    let verdict = match result.get("verdict").filter(|v| truthy(v)) {
        None => return Some(None),
        Some(verdict) => verdict.as_object()?,
    };
    match verdict.get("kind") {
        None | Some(Value::Null) => return Some(None),
        Some(Value::String(kind)) if kind == "insufficient" => return Some(None),
        _ => {}
    }
    let bands = match result.get("bands").filter(|b| truthy(b)) {
        None => return Some(None),
        Some(bands) => bands.as_array()?,
    };
    let rated: Vec<f64> = bands
        .iter()
        .filter_map(|band| match band.as_object()?.get("interviewRate")? {
            Value::Bool(flag) => Some(f64::from(u8::from(*flag))),
            Value::Number(n) => n.as_f64(),
            _ => None,
        })
        .collect();
    Some((rated.len() >= 2).then(|| Num::Float(rated[rated.len() - 1] - rated[0])))
}

/// `career_ops.score_separation(career_ops.calibrate())`.
pub fn score_separation(root: &Path, repo: &Path) -> Option<Option<Num>> {
    match calibrate(root, repo, &|name| std::env::var_os(name))? {
        Some(result) => separation(&result),
        None => Some(None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn separation_is_the_top_band_minus_the_bottom_one() {
        let bands =
            json!([{"interviewRate": 10}, {"interviewRate": null}, {"interviewRate": 35.5}]);
        let enough = json!({"verdict": {"kind": "separates"}, "bands": bands});
        assert_eq!(separation(&enough), Some(Some(Num::Float(25.5))));
        let thin = json!({"verdict": {"kind": "insufficient"}, "bands": bands});
        assert_eq!(separation(&thin), Some(None));
        let one = json!({"verdict": {"kind": "flat"}, "bands": [{"interviewRate": 1}]});
        assert_eq!(separation(&one), Some(None));
        assert_eq!(separation(&json!({})), Some(None));
    }

    // The values below were recorded from `career_ops` and `strategy`.
    #[test]
    fn headings_read_as_python_reads_them() {
        let read = |line: &str| heading(&line.chars().collect::<Vec<_>>());
        for (line, company, role) in [
            (
                "# Evaluation: Example Widgets \u{2014} Engineer",
                "Example Widgets",
                "Engineer",
            ),
            ("# Acme -- Staff Engineer", "Acme", "Staff Engineer"),
            ("# Acme - Backend - Remote", "Acme", "Backend - Remote"),
            ("# Report: A: B \u{2013} C  ", "A: B", "C"),
        ] {
            assert_eq!(read(line), Some((company.into(), role.into())), "{line}");
        }
        for line in ["#Acme \u{2014} x", "## Acme \u{2014} x", "# Acme Engineer"] {
            assert_eq!(read(line), None, "{line}");
        }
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
        let rows: Vec<_> = tracker_rows(root.path(), &[])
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

    fn application(company: &str, tier: Option<&str>, stage: &str, day: u8, origin: &str) -> Pairs {
        let text = |value: &str| Canon::Str(value.into());
        vec![
            (text("company"), text(company)),
            (text("tier"), tier.map_or(Canon::Null, text)),
            (text("stage"), text(stage)),
            (text("at"), text(&format!("day-{day:02}"))),
            (text("origin"), text(origin)),
        ]
    }

    #[test]
    fn the_practice_pass_rate_matches_python() {
        let row = application;
        let practice = Some("practice");
        let rate = |rows: &[Pairs]| practice_pass_rate(rows).unwrap();
        let joined = [
            row("Acme", practice, "screen", 1, ""),
            row("acme\u{1c}Inc", None, "onsite", 2, ""),
            row("Globex", practice, "screen", 1, ""),
        ];
        assert_eq!(rate(&joined), Some(Num::Float(0.5)));
        let unsorted = [
            row("Acme", Some("dream"), "onsite", 5, ""),
            row("Acme", practice, "screen", 1, ""),
        ];
        assert_eq!(rate(&unsorted), None);
        let history = [
            row("Acme", practice, "screen", 1, ""),
            row("Acme", Some("history"), "offer", 2, "notion"),
        ];
        assert_eq!(rate(&history), Some(Num::Float(1.0)));
        let rejected = [
            row("Acme", practice, "rejected", 1, "notion"),
            row("Globex", practice, "rejected", 1, ""),
        ];
        assert_eq!(rate(&rejected), Some(Num::Float(0.0)));
        assert_eq!(rate(&[row("Acme", practice, "applied", 1, "")]), None);
    }

    /// A data root, a repo with a manifest and `calibrate.mjs` in the release
    /// folder that the manifest names.
    #[test]
    fn calibrate_answers_as_python_does() {
        let dir = tempfile::tempdir().unwrap();
        let (root, repo) = (dir.path().join("home"), dir.path().join("repo"));
        std::fs::create_dir_all(root.join("career-ops")).unwrap();
        let manifest = repo.join("config/career-ops.yaml");
        let good = "tag: v1\ncommit: abc\nfeatures:\n  scan: kept\n";
        write(&manifest, good);
        let release = dir.path().join("careerbrew/career-ops/v1-abc");
        std::fs::create_dir_all(&release).unwrap();
        let var = |name: &str| {
            ["HOME", "XDG_DATA_HOME"]
                .contains(&name)
                .then(|| dir.path().as_os_str().to_owned())
        };
        let run = || calibrate(&root, &repo, &var);
        assert_eq!(run(), Some(None), "no calibrate.mjs");
        let script = release.join("calibrate.mjs");
        write(&script, "console.log(JSON.stringify({a: 1}));\n");
        assert_eq!(run(), Some(Some(json!({"a": 1}))), "env unset");
        for bad in ["tag: v1\ncommit: abc\n", "features: [scan]\n", "- a\n", ""] {
            write(&manifest, bad);
            assert_eq!(run(), Some(None), "{bad:?}");
        }
        write(&manifest, good);
        write(&script, "console.log('{}');\nprocess.exitCode = 1;\n");
        assert_eq!(run(), Some(None), "node exit 1");
        write(&script, "console.log('no data yet');\n");
        assert_eq!(run(), Some(None), "not JSON");
    }
}
