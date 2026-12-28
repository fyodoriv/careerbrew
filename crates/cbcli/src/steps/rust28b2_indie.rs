//! `indie run` (US-112), the usual run: the scan, the ranking, who gets a
//! session, and the run page. Called by `rust28b2::run` when its narrow
//! case (a word for the session cap) does not apply.
//!
//! Python's `indie.plan` (`scan`, `rank`, `next_action`, `progress`),
//! `runs.indie_day` and `report.finish` are the reference. Served: the text
//! form, run pages on or off, every bet state, logged days, readings, a
//! goal and income records, each bet's `git log` and `TASKS.md`.
//!
//! It refuses (exit 64, and Python runs it) before any write or event when:
//! - a setting, bet or record has a type Python would read otherwise
//!   (a string session cap, a bet with no state or path, an hour that is
//!   not a number, a day not `YYYY-MM-DD`);
//! - a bet's path is not absolute, or a folder name holds a control
//!   character;
//! - a `TASKS.md` or a task backend file is not UTF-8 or holds a rare line
//!   break, or `gh` answers JSON Python would raise on;
//! - a commit stamp is not strict ISO;
//! - the data root is not a plain absolute path.
use super::rust14::{get, read_yaml};
use super::rust28b2::{absent, git_out, key, outcome_subject, py_iso, small_int, truthy};
use super::unowned::{summaries, Summary};
use super::Ctx;
use crate::args::Parsed;
use crate::registry::Json;
use crate::Outcome;
use careerbrew_vault::canon::Canon;
use std::io::Write;
use std::path::Path;

const RUN: &str = "indie-day";
const KEEP_PER_RUN: usize = 20;
const MAX_NEXT: usize = 12;
const EXPLORE: f64 = 0.3;
const COMMAND: &str = "careerbrew indie run";

/// Unrounded score for a bet with at least one session, also used by the seeded comparison.
pub fn session_score(outcomes: f64, hours: f64, plays: usize, total: usize) -> f64 {
    let y = if hours > 0.0 { outcomes / hours } else { 0.0 };
    y / (y + 1.0) + EXPLORE * (((total + 1) as f64).ln() / plays as f64).sqrt()
}

struct Bet {
    id: String,
    state: String,
    kind: String,
    path: String,
    origin: Option<Canon>,
    lack: Vec<&'static str>,
    decided: usize,
    /// It has a measure command and a reading is due.
    measure_due: bool,
    due: bool,
}

struct Ranked {
    bet: String,
    state: String,
    kind: String,
    order: u8,
    score: Option<f64>,
    recent: usize,
    reason: String,
    next: Next,
    rank: usize,
    slot: bool,
}

#[derive(Default)]
struct Item {
    label: String,
    id: String,
    evidence: String,
    why: String,
    command: String,
}

/// A data root Python's `Path` prints the same way.
fn plain_root(root: &Path) -> bool {
    let Some(text) = root.to_str() else {
        return false;
    };
    root.is_absolute()
        && text.len() > 1
        && !text.ends_with('/')
        && !text.contains("//")
        && !text.contains("/./")
        && !text.ends_with("/.")
}

/// A path `Path(text)` prints back unchanged: absolute, no empty, `.` or
/// `..` part, no control character.
fn plain_path(text: &str) -> bool {
    text.starts_with('/')
        && text.len() > 1
        && !text.chars().any(char::is_control)
        && text[1..]
            .split('/')
            .all(|part| !part.is_empty() && part != ".")
}

fn is_dir(path: &str) -> bool {
    Path::new(path).is_dir()
}

/// A saved `~/...` path that is no folder. Python does not expand `~` here,
/// so it lists the bet as gone and runs nothing in it.
fn unexpanded_gone(text: &str) -> bool {
    text.strip_prefix('~').is_some_and(plain_path) && !is_dir(text)
}

/// `indie.bet_id`: lowercase, each run of other characters one dash.
fn bet_id(name: &str) -> String {
    let mut out = String::new();
    let mut dash = false;
    for c in name.to_lowercase().chars() {
        if c.is_ascii_lowercase() || c.is_ascii_digit() {
            if dash && !out.is_empty() {
                out.push('-');
            }
            dash = false;
            out.push(c);
        } else {
            dash = true;
        }
    }
    out.chars().take(40).collect()
}

/// `str(Path(text))`: no empty or `.` part, no trailing slash. Exactly two
/// leading slashes stay; three or more are one.
pub(super) fn py_path(text: &str) -> String {
    let parts: Vec<&str> = text
        .split('/')
        .filter(|part| !part.is_empty() && *part != ".")
        .collect();
    let joined = parts.join("/");
    let root = match text.len() - text.trim_start_matches('/').len() {
        0 => "",
        2 => "//",
        _ => "/",
    };
    if root.is_empty() && joined.is_empty() {
        ".".to_owned()
    } else {
        format!("{root}{joined}")
    }
}

/// `str(Path(folder) / name)` for a folder `py_path` returned.
fn child(folder: &str, name: &str) -> String {
    match folder {
        "." => name.to_owned(),
        "/" | "//" => format!("{folder}{name}"),
        _ => format!("{folder}/{name}"),
    }
}

/// The folder's subfolders, as `iterdir` plus `is_dir` sees them: names
/// that do not start with a dot, sorted. None for a name that is not UTF-8
/// or holds a control character.
fn subdirs(dir: &str) -> Option<Vec<String>> {
    let mut out = Vec::new();
    for entry in std::fs::read_dir(dir).ok()? {
        let entry = entry.ok()?;
        // A file is never a repo, whatever its name (macOS writes `Icon\r`).
        if !entry.path().is_dir() {
            continue;
        }
        let name = entry.file_name().into_string().ok()?;
        if name.starts_with('.') {
            continue;
        }
        if name.chars().any(char::is_control) {
            return None;
        }
        out.push(name);
    }
    out.sort();
    Some(out)
}

/// A repo `indie.found_repos` returns.
pub(super) struct Repo {
    pub id: String,
    pub path: String,
    pub origin: String,
}

/// `indie.found_repos`: each repo under the roots, one per origin.
pub(super) fn found_repos(roots: &[String], want: &[String]) -> Option<Vec<Repo>> {
    let mut out: Vec<Repo> = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    for root in roots {
        if !is_dir(root) {
            continue;
        }
        let level1 = subdirs(root)?;
        let mut all: Vec<String> = level1.iter().map(|d| child(root, d)).collect();
        for d in &level1 {
            let path = child(root, d);
            if Path::new(&child(&path, ".git")).exists() || d.ends_with(".noindex") {
                continue;
            }
            for e in subdirs(&path)? {
                all.push(child(&path, &e));
            }
        }
        for d in all {
            let name = d.rsplit('/').next()?;
            let ident = bet_id(name);
            if !is_dir(&child(&d, ".git"))
                || ident.is_empty()
                || (!want.is_empty() && !want.contains(&ident))
                || out.iter().any(|repo| repo.id == ident)
            {
                continue;
            }
            let origin = git_out(&d, &["remote", "get-url", "origin"])?;
            if !origin.is_empty() && seen.contains(&origin) {
                continue;
            }
            seen.push(origin.clone());
            out.push(Repo {
                id: ident,
                path: d,
                origin,
            });
        }
    }
    Some(out)
}

/// The roots and wanted ids `found_repos` takes, from the two settings.
pub(super) fn scan_scope(
    roots: &str,
    want: &str,
    home: &str,
) -> Option<(Vec<String>, Vec<String>)> {
    if roots.chars().chain(want.chars()).any(char::is_control) {
        return None;
    }
    let mut folders = Vec::new();
    for part in roots.split(',').map(str::trim).filter(|p| !p.is_empty()) {
        let path = crate::events::expand_user(part, Some(home.to_owned()))?;
        folders.push(py_path(&path));
    }
    let want = want
        .split(',')
        .filter(|n| !n.trim().is_empty())
        .map(bet_id)
        .collect();
    Some((folders, want))
}

/// `indie.scan`'s change to the bets: a `proposed` bet for each new repo and
/// the new path of a moved one. Returns the added ids and whether anything
/// changed. None for a bet that is no map.
pub(super) fn merge_scan(
    bets: &mut Vec<(Canon, Canon)>,
    found: &[Repo],
) -> Option<(Vec<String>, bool)> {
    let text = |v: &str| Canon::Str(v.to_owned());
    let mut added = Vec::new();
    let mut changed = false;
    for repo in found {
        let id = text(&repo.id);
        let Some((_, bet)) = bets.iter_mut().find(|(key, _)| *key == id) else {
            let fields = [
                ("path", text(&repo.path)),
                ("origin", text(&repo.origin)),
                ("kind", text("")),
                ("hypothesis", text("")),
                ("metric", text("")),
                ("success", Canon::Null),
                ("pivot", Canon::Null),
                ("higher_is_better", Canon::Bool(true)),
                ("measure", text("")),
                ("state", text("proposed")),
                ("decided_at", text("")),
            ];
            let fields = fields.map(|(k, v)| (text(k), v)).to_vec();
            bets.push((id, Canon::Map(fields)));
            added.push(repo.id.clone());
            changed = true;
            continue;
        };
        let Canon::Map(fields) = bet else {
            return None;
        };
        let path = text(&repo.path);
        match fields.iter_mut().find(|(key, _)| *key == text("path")) {
            Some((_, old)) if *old == path => {}
            Some((_, old)) => {
                *old = path;
                changed = true;
            }
            None => {
                fields.push((text("path"), path));
                changed = true;
            }
        }
    }
    Some((added, changed))
}

/// The text `indie._save` writes.
pub(super) fn bets_yaml(bets: &[(Canon, Canon)]) -> Option<String> {
    crate::pyyaml::safe_dump(&Canon::Map(vec![(
        Canon::Str("bets".into()),
        Canon::Map(bets.to_vec()),
    )]))
}

/// `indie.ready`: what a bet lacks before it may be active.
fn ready(b: &Canon) -> Vec<&'static str> {
    let mut lack = Vec::new();
    for f in ["kind", "hypothesis", "metric"] {
        if !key(b, f).is_some_and(truthy) {
            lack.push(f);
        }
    }
    for f in ["success", "pivot"] {
        if matches!(key(b, f), None | Some(Canon::Null)) {
            lack.push(f);
        }
    }
    if !key(b, "measure").is_some_and(truthy) {
        lack.push("measure");
    }
    lack
}

fn read_list(store: &careerbrew_vault::store::Store<'_>, path: &Path) -> Option<Vec<Canon>> {
    if absent(path) {
        return Some(Vec::new());
    }
    let rows = store.read_jsonl(path, false).ok()?;
    rows.iter()
        .all(|r| matches!(r, Canon::Map(_)))
        .then_some(rows)
}

/// The local time `days` days before `at`, as Python's aware arithmetic
/// gives it (the wall clock moves, the offset follows the zone).
fn days_before(
    at: &chrono::DateTime<chrono::FixedOffset>,
    days: i64,
    zone: chrono_tz::Tz,
) -> Option<chrono::DateTime<chrono::FixedOffset>> {
    let naive = at.naive_local() - chrono::Duration::days(days);
    careerbrew_memory::memory_sync::local_naive(zone, naive)
}

/// `len(indie.outcome_times(b, since))`.
fn outcomes_since(path: &str, since: &chrono::DateTime<chrono::FixedOffset>) -> Option<usize> {
    outcome_times(path, since).map(|times| times.len())
}

/// `indie.outcome_times(b, since)`.
pub(super) fn outcome_times(
    path: &str,
    since: &chrono::DateTime<chrono::FixedOffset>,
) -> Option<Vec<chrono::DateTime<chrono::FixedOffset>>> {
    let reference = git_out(
        path,
        &["symbolic-ref", "--short", "refs/remotes/origin/HEAD"],
    )?;
    let reference = if reference.is_empty() {
        "HEAD".to_owned()
    } else {
        reference
    };
    let since_arg = format!("--since={}", py_iso(since));
    let out = git_out(
        path,
        &[
            "log",
            "--first-parent",
            &reference,
            &since_arg,
            "--format=%cI%x09%s",
        ],
    )?;
    if out.contains([
        '\r', '\x0b', '\x0c', '\x1c', '\x1d', '\x1e', '\u{85}', '\u{2028}', '\u{2029}',
    ]) {
        return None;
    }
    let mut times = Vec::new();
    for line in out.lines() {
        let Some((stamp, subject)) = line.split_once('\t') else {
            continue;
        };
        if outcome_subject(subject) {
            let strict = stamp.len() >= 20
                && careerbrew_vault::clock::aware_at(stamp).is_some()
                && stamp.as_bytes()[10] == b'T'
                && !stamp.contains(['t', 'z', ' ']);
            if !strict {
                return None;
            }
            times.push(careerbrew_vault::clock::aware_at(stamp)?);
        }
    }
    Some(times)
}

/// One `next` action; `number`, `id`, `priority` and `line` show only in the
/// JSON plan.
struct Next {
    kind: &'static str,
    number: Option<u64>,
    id: Option<String>,
    priority: Option<String>,
    line: Option<usize>,
    act: String,
}

impl Next {
    fn new(kind: &'static str, act: String) -> Self {
        Self {
            kind,
            number: None,
            id: None,
            priority: None,
            line: None,
            act,
        }
    }

    fn json(&self) -> String {
        let mut out = format!("{{\"kind\": {}", text_json(self.kind));
        if let Some(number) = self.number {
            out.push_str(&format!(", \"number\": {number}"));
        }
        if let Some(id) = &self.id {
            out.push_str(&format!(", \"id\": {}", text_json(id)));
        }
        if let Some(priority) = &self.priority {
            out.push_str(&format!(", \"priority\": {}", text_json(priority)));
        }
        if let Some(line) = self.line {
            out.push_str(&format!(", \"line\": {line}"));
        }
        out.push_str(&format!(", \"do\": {}}}", text_json(&self.act)));
        out
    }
}

fn text_json(text: &str) -> String {
    let mut out = String::new();
    crate::render::py_string(text, &mut out);
    out
}

fn texts_json(items: &[&str]) -> String {
    let items: Vec<String> = items.iter().map(|item| text_json(item)).collect();
    format!("[{}]", items.join(", "))
}

/// `indie.session_start` as JSON. Err is Python's error for a models file
/// with no default alias; None refuses a setting of another type.
fn session_start(settings: &Canon) -> Option<Result<String, String>> {
    let setting = |name: &str, default: &str| match get(settings, name) {
        None => Some(default.to_owned()),
        // `str(None)`: no alias and no effort has that name.
        Some(Canon::Null) => Some("None".to_owned()),
        Some(Canon::Str(text))
            if !text.contains(['\'', '\\']) && !text.chars().any(char::is_control) =>
        {
            Some(text.clone())
        }
        Some(_) => None,
    };
    let mut alias = setting("indie_session_model", "opus")?;
    let mut effort = setting("indie_session_effort", "low")?;
    // The checkout in use, not the folder the program was built in.
    let config = super::unowned::repo_root()?.join("config");
    careerbrew_voice::models::set_config_dir(Some(config));
    let known = careerbrew_voice::models::session_models().ok()?;
    let mut warnings = Vec::new();
    if !known.contains_key(&alias) {
        if !known.contains_key("opus") {
            return Some(Err("error: config/models.yaml has no session_models alias 'opus'; add `opus: <model id>` under session_models (breaks US-112)".to_owned()));
        }
        warnings.push(format!("indie_session_model '{alias}' is not in session_models in config/models.yaml; using opus (fix: careerbrew config set indie_session_model <alias>)"));
        alias = "opus".to_owned();
    }
    let efforts = ["low", "medium", "high", "xhigh", "max"];
    if !efforts.contains(&effort.as_str()) {
        warnings.push(format!("indie_session_effort '{effort}' is not one of {}; using low (fix: careerbrew config set indie_session_effort <level>)", efforts.join(", ")));
        effort = "low".to_owned();
    }
    let mut out = format!(
        "{{\"model\": {}, \"model_id\": {}, \"effort\": {}",
        text_json(&alias),
        text_json(known.get(&alias)?),
        text_json(&effort)
    );
    if !warnings.is_empty() {
        out.push_str(&format!(
            ", \"warning\": {}",
            text_json(&warnings.join("; "))
        ));
    }
    out.push('}');
    Some(Ok(out))
}

/// `reading_due`: no first reading day is set, or it has come.
fn reading_due(b: &Canon, day: &str) -> Option<bool> {
    match key(b, "first_reading") {
        Some(value) if truthy(value) => Some(day >= str_of(Some(value))?),
        _ => Some(true),
    }
}

/// `indie_dashboard.task_backend`: the declared backend and repository.
/// None refuses a config file Python would raise on.
fn task_backend(path: &str) -> Option<(String, String)> {
    let known = |v: &str| matches!(v, "tasks-md" | "github-issues" | "jira");
    for name in ["Agentfile.yaml", ".agents/tasks.config.yaml"] {
        let file = Path::new(path).join(name);
        if !file.is_file() {
            continue;
        }
        let text = std::fs::read_to_string(&file).ok()?;
        let data = match careerbrew_vault::json_yaml::yaml_read(&text) {
            Ok(data) => data,
            // Python skips a file that is not YAML.
            Err(_) if careerbrew_vault::json_yaml::yaml_error_line(&text).is_some() => continue,
            Err(_) => return None,
        };
        if !matches!(data, Canon::Map(_)) {
            continue;
        }
        if let Some(value) = str_of(key(&data, "task_backend")).filter(|v| known(v)) {
            let repo = str_of(key(&data, "repo")).unwrap_or_default();
            return Some((value.to_owned(), repo.to_owned()));
        }
    }
    let file = Path::new(path).join(".tasksmd.json");
    if file.is_file() {
        let text = std::fs::read_to_string(&file).ok()?;
        if let Ok(serde_json::Value::Object(data)) = serde_json::from_str(&text) {
            let value = data
                .get("task_backend")
                .filter(|v| !v.is_null() && v.as_str() != Some(""))
                .or_else(|| data.get("backend"));
            if let Some(value) = value.and_then(|v| v.as_str()).filter(|v| known(v)) {
                return Some((value.to_owned(), String::new()));
            }
        }
    }
    Some(("tasks-md".to_owned(), String::new()))
}

/// `indie_dashboard.slug`: `owner/name` of a GitHub origin, or "".
fn slug(origin: &str) -> Option<String> {
    let re =
        regex::Regex::new(r"github\.com[:/]([A-Za-z0-9_.-]+)/([A-Za-z0-9_.-]+?)(?:\.git)?/?\n?$")
            .ok()?;
    Some(
        re.captures(origin)
            .map(|m| format!("{}/{}", &m[1], &m[2]))
            .unwrap_or_default(),
    )
}

/// `gh`'s standard output; None for a missing, failing or slow `gh`.
fn gh_output(args: &[&str]) -> Option<String> {
    use std::io::Read;
    use std::process::{Command, Stdio};
    let mut child = Command::new("gh")
        .args(args)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut pipe = child.stdout.take()?;
    let (send, receive) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let read = pipe.read_to_end(&mut bytes);
        let _ = send.send(read.ok().map(|_| bytes));
    });
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    let status = loop {
        if let Some(status) = child.try_wait().ok()? {
            break status;
        }
        if std::time::Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return None;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    };
    let left = deadline.saturating_duration_since(std::time::Instant::now());
    let bytes = receive.recv_timeout(left).ok()??;
    status.success().then(|| String::from_utf8(bytes).ok())?
}

/// `indie._issue_action`: None refuses an answer Python would raise on.
fn issue_action(repo: &str, bet: &str) -> Option<Next> {
    let plan = |act: &str| Some(Next::new("plan", act.to_owned()));
    let unavailable = || plan("check the GitHub task queue for this bet");
    let repo_shape = regex::Regex::new(r"^[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+\n?$").ok()?;
    if !repo_shape.is_match(repo) {
        return unavailable();
    }
    let url = format!("repos/{repo}/issues?state=open&labels=tasks.md&per_page=100");
    let Some(pages) = gh_output(&[
        "api",
        "--hostname",
        "github.com",
        "--paginate",
        "--slurp",
        &url,
    ])
    .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok()) else {
        return unavailable();
    };
    let blocked = regex::Regex::new(r"(?m)^- \*\*Blocked(?: by)?\*\*:").ok()?;
    let task = regex::Regex::new(r"(?m)^- \*\*ID\*\*: ([a-zA-Z0-9_-]+)\s*$").ok()?;
    let tag = regex::Regex::new(r"(?m)^- \*\*Bet\*\*: (\S+)\s*$").ok()?;
    let mut choices = Vec::new();
    for page in pages.as_array()? {
        for issue in page.as_array()? {
            let labels: Vec<&str> = issue
                .get("labels")?
                .as_array()?
                .iter()
                .map(|label| label.get("name")?.as_str())
                .collect::<Option<_>>()?;
            let body = match issue.get("body")? {
                serde_json::Value::Null => "",
                serde_json::Value::String(text) => text,
                _ => return None,
            };
            if issue.get("pull_request").is_some()
                || labels.contains(&"blocked")
                || blocked.is_match(body)
            {
                continue;
            }
            let priority = (0..4)
                .map(|i| format!("P{i}"))
                .find(|p| labels.contains(&format!("priority/{p}").as_str()))
                .unwrap_or_else(|| "Z".to_owned());
            let number = issue.get("number")?.as_u64()?;
            let id = task
                .captures(body)
                .map_or_else(|| number.to_string(), |m| m[1].to_owned());
            let other = tag.captures(body).is_none_or(|m| &m[1] != bet);
            choices.push((other, priority, number, id));
        }
    }
    match choices.into_iter().min() {
        Some((_, priority, number, id)) => Some(Next {
            act: format!("deliver task {id} in issue #{number}"),
            id: Some(id),
            priority: Some(if priority == "Z" {
                String::new()
            } else {
                priority
            }),
            ..Next::new("task", String::new())
        }),
        None => plan("no open unblocked issue: add the next task for this bet, or pause the bet"),
    }
}

/// `connectors.github_red_pr`: the GitHub source a red pull request is read
/// with.
struct RedPrs {
    transport: careerbrew_sources::transport::Transport,
    allowed: Option<Vec<String>>,
    token: String,
}

const RED_PR_QUERY: &str = "query($filter: String!) {\n  search(type: ISSUE, first: 10, query: $filter) {\n    nodes { ... on PullRequest { number state viewerDidAuthor repository { nameWithOwner }\n      commits(last: 1) { nodes { commit { statusCheckRollup { state } } } }\n    } }\n  }\n}";

/// The source `github_red_pr` picks. `Some(None)`: no query can run, so no
/// pull request is red. None: a setting cannot be read.
fn red_source(root: &Path) -> Option<Option<RedPrs>> {
    let policy = careerbrew_setup::plugins::effective_policy().ok()?;
    let strings = |name: &str| -> Option<Option<Vec<String>>> {
        match policy.get(name) {
            None | Some(serde_json::Value::Null) => Some(None),
            Some(list) => list
                .as_array()?
                .iter()
                .map(|item| item.as_str().map(str::to_owned))
                .collect::<Option<Vec<_>>>()
                .map(Some),
        }
    };
    if strings("allowed_connectors")?.is_some_and(|kinds| !kinds.iter().any(|k| k == "github")) {
        return Some(None);
    }
    let allowed = strings("allowed_hosts")?;
    let context = careerbrew_vault::transfer::Context::from_env().ok()?;
    let store = context.store();
    let plugins = careerbrew_setup::redaction::installed()?;
    let sources = super::rust28b2_collect::evidence_sources(root, &store, &plugins)?;
    let api = "https://api.github.com";
    let Some((_, Canon::Map(source))) = sources.iter().find(|(_, row)| {
        let Canon::Map(row) = row else { return false };
        matches!(get_pair(row, "kind"), Some(Canon::Str(kind)) if kind == "github")
            && match get_pair(row, "api") {
                None | Some(Canon::Null) => true,
                Some(Canon::Str(url)) => url.is_empty() || url.trim_end_matches('/') == api,
                Some(_) => false,
            }
    }) else {
        return Some(None);
    };
    let Some(Canon::Str(reference)) = get_pair(source, "token") else {
        return Some(None);
    };
    let transport = careerbrew_sources::transport::Transport::from_env();
    if transport.requires_proxy_handoff() {
        eprintln!(
            "note: failing pull requests were not checked: this proxy setting is not supported"
        );
        return Some(None);
    }
    let Ok(token) = careerbrew_sources::transport::secret(reference) else {
        return Some(None);
    };
    Some(Some(RedPrs {
        transport,
        allowed,
        token,
    }))
}

fn get_pair<'a>(map: &'a [(Canon, Canon)], name: &str) -> Option<&'a Canon> {
    map.iter()
        .find(|(k, _)| matches!(k, Canon::Str(k) if k == name))
        .map(|(_, v)| v)
}

impl RedPrs {
    /// The oldest open pull request of mine with failing checks in `origin`.
    fn number(&self, origin: &str) -> Option<u64> {
        red_number(origin, |body| {
            self.transport
                .within(std::time::Duration::from_secs(5))
                .post_json(
                    "https://api.github.com/graphql",
                    &[("Authorization", format!("Bearer {}", self.token))],
                    body,
                    self.allowed.as_deref(),
                )
                .ok()
        })
    }
}

/// Sends the search for `origin` and reads the oldest red pull request.
fn red_number(
    origin: &str,
    send: impl FnOnce(&serde_json::Value) -> Option<serde_json::Value>,
) -> Option<u64> {
    let (repo, query) = red_query(origin)?;
    let answer = send(&serde_json::json!({"query": RED_PR_QUERY, "variables": {"filter": query}}))?;
    let failed = answer.get("errors").is_some_and(|errors| {
        !errors.is_null() && errors.as_array().is_none_or(|list| !list.is_empty())
    });
    if failed {
        return None;
    }
    for pr in answer
        .get("data")?
        .get("search")?
        .get("nodes")?
        .as_array()?
    {
        let owner = pr.get("repository");
        if pr.get("state")?.as_str()? != "OPEN"
            || pr.get("viewerDidAuthor")?.as_bool() != Some(true)
            || careerbrew_learn::casefold(owner?.get("nameWithOwner")?.as_str()?)
                != careerbrew_learn::casefold(&repo)
        {
            continue;
        }
        let commits = pr.get("commits")?.get("nodes")?.as_array()?;
        let state = match commits.last() {
            Some(last) => last
                .get("commit")?
                .get("statusCheckRollup")
                .and_then(|rollup| rollup.get("state"))
                .and_then(serde_json::Value::as_str),
            None => None,
        };
        if matches!(state, Some("FAILURE" | "ERROR")) {
            if let Some(number) = pr.get("number")?.as_u64().filter(|n| *n > 0) {
                return Some(number);
            }
        }
    }
    None
}

/// The repo of a GitHub remote, and the search for its failing pull requests.
fn red_query(origin: &str) -> Option<(String, String)> {
    let shape = regex::Regex::new(r"^(?:https://github\.com/|git@github\.com:|ssh://git@github\.com/)([a-zA-Z0-9-]+/[a-zA-Z0-9_.-]+?)(?:\.git)?/?$").ok()?;
    let repo = shape.captures(origin)?.get(1)?.as_str().to_owned();
    let query = format!("repo:{repo} is:pr is:open author:@me status:failure sort:created-asc");
    Some((repo, query))
}

/// `indie.next_action`.
fn next_action(
    path: &str,
    bet: &str,
    origin: Option<&Canon>,
    red: Option<&RedPrs>,
) -> Option<Next> {
    if let Some(red) = red {
        let remote = git_out(path, &["remote", "get-url", "origin"])?;
        if let Some(number) = red.number(&remote) {
            let mut action = Next::new("red_pr", format!("fix failing checks on PR #{number}"));
            action.number = Some(number);
            return Some(action);
        }
    }
    let (backend, declared) = task_backend(path)?;
    if backend == "github-issues" {
        let repo = if declared.is_empty() {
            match origin {
                None => String::new(),
                Some(Canon::Str(origin)) => slug(origin)?,
                Some(_) => return None,
            }
        } else {
            declared
        };
        return issue_action(&repo, bet);
    }
    let Ok(bytes) = std::fs::read(format!("{path}/TASKS.md")) else {
        return Some(Next::new(
            "plan",
            "no TASKS.md: add the first task for this bet, with its hypothesis and measurement"
                .to_owned(),
        ));
    };
    let text = String::from_utf8(bytes).ok()?;
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    if text.contains([
        '\x0b', '\x0c', '\x1c', '\x1d', '\x1e', '\x1f', '\u{85}', '\u{2028}', '\u{2029}',
    ]) {
        return None;
    }
    struct Task {
        priority: String,
        id: String,
        line: usize,
        blocked: bool,
        matches_bet: bool,
    }
    let heading = regex::Regex::new(r"^## (P[0-9])\b").ok()?;
    let mut priority = String::new();
    let mut fallback = None;
    let mut task: Option<Task> = None;
    let lines = text.lines().chain(std::iter::once("- [ ] end"));
    for (n, line) in lines.enumerate() {
        let n = n + 1;
        if let Some(found) = heading.captures(line) {
            priority = found[1].to_owned();
        }
        if line.starts_with("- ") || line.starts_with('#') {
            if let Some(t) = &task {
                if !t.blocked {
                    let at = if t.id.is_empty() {
                        format!("at line {}", t.line)
                    } else {
                        t.id.clone()
                    };
                    let action = Next {
                        id: Some(t.id.clone()),
                        priority: Some(t.priority.clone()),
                        line: Some(t.line),
                        ..Next::new("task", format!("deliver task {at} in TASKS.md"))
                    };
                    if t.matches_bet {
                        return Some(action);
                    }
                    fallback.get_or_insert(action);
                }
            }
            task = (line.starts_with("- [ ] ") && line.len() > 6).then(|| Task {
                priority: priority.clone(),
                id: String::new(),
                line: n,
                blocked: false,
                matches_bet: false,
            });
        } else if let Some(t) = task.as_mut().filter(|_| line.starts_with("  ")) {
            let rest = line.trim_start_matches(char::is_whitespace);
            if let Some(id) = rest.strip_prefix("- **ID**: ") {
                let id: String = id.chars().take_while(|c| !c.is_whitespace()).collect();
                if !id.is_empty() {
                    t.id = id;
                }
            }
            if let Some(value) = rest.strip_prefix("- **Bet**:") {
                if value.starts_with(char::is_whitespace) && value.split_whitespace().count() == 1 {
                    t.matches_bet = value.trim() == bet;
                }
            }
            if rest.starts_with("- **Blocked**:") || rest.starts_with("- **Blocked by**:") {
                t.blocked = true;
            }
        }
    }
    if fallback.is_some() {
        return fallback;
    }
    Some(Next::new(
        "plan",
        "no open unblocked task: add the next task for this bet, or pause the bet".to_owned(),
    ))
}

/// A sum of JSON numbers as Python's `sum` gives it: (value, is a float).
fn py_sum(values: &[&Canon]) -> Option<(f64, bool)> {
    let mut whole: i64 = 0;
    let mut float: Option<f64> = None;
    for value in values {
        match (value, float) {
            (Canon::Int(_), None) => whole = whole.checked_add(small_int(value)?)?,
            (Canon::Int(_), Some(f)) => float = Some(f + small_int(value)? as f64),
            (Canon::Float(x), None) if x.is_finite() => float = Some(whole as f64 + x),
            (Canon::Float(x), Some(f)) if x.is_finite() => float = Some(f + x),
            _ => return None,
        }
    }
    Some(match float {
        Some(f) => (f, true),
        None => (whole as f64, false),
    })
}

fn str_of(value: Option<&Canon>) -> Option<&str> {
    match value {
        Some(Canon::Str(text)) => Some(text),
        _ => None,
    }
}

/// `indie run` beyond the narrow case; None refuses.
pub fn usual(args: &Parsed, ctx: &Ctx, terms: &[String]) -> Option<Outcome> {
    let json = args.flag("json");
    if !plain_root(&ctx.root) {
        return None;
    }
    let root = &ctx.root;
    let settings = read_yaml(root, "settings.yaml")?;
    if !matches!(settings, Canon::Map(_)) {
        return None;
    }
    // `config.get("indie_red_first") is True`.
    let red = if matches!(get(&settings, "indie_red_first"), Some(Canon::Bool(true))) {
        let Some(source) = red_source(root) else {
            return Some(Outcome {
                stdout: String::new(),
                stderr: "error: failing pull requests cannot be read here (a connector setting cannot be read); set indie_red_first to false with careerbrew config set indie_red_first false\n".into(),
                code: 2,
                emit_event: false,
            });
        };
        source
    } else {
        None
    };
    let start = match session_start(&settings)? {
        Ok(start) => start,
        Err(error) => {
            return Some(Outcome {
                stdout: super::say_text(&error, terms),
                stderr: String::new(),
                code: 2,
                emit_event: false,
            })
        }
    };
    let cap = match get(&settings, "work_session_cap") {
        None => 3,
        Some(value @ Canon::Int(_)) => small_int(value)?,
        Some(_) => return None,
    };
    let pages = match get(&settings, "run_pages") {
        None => true,
        Some(Canon::Bool(on)) => *on,
        Some(_) => return None,
    };
    let roots_text = match get(&settings, "indie_roots") {
        None => "~/apps".to_owned(),
        Some(Canon::Str(text)) => text.clone(),
        Some(_) => return None,
    };
    let want_text = match get(&settings, "indie_repos") {
        None => String::new(),
        Some(Canon::Str(text)) => text.clone(),
        Some(_) => return None,
    };
    let home = std::env::var("HOME").ok()?;
    let (roots, want) = scan_scope(&roots_text, &want_text, &home)?;

    let context = careerbrew_vault::transfer::Context::from_env().ok()?;
    let store = context.store();
    let indie = root.join("indie");
    let bets_path = indie.join("bets.yaml");
    let doc = if absent(&bets_path) {
        Canon::Map(Vec::new())
    } else {
        store
            .read_yaml(&bets_path, Canon::Map(Vec::new()), false)
            .ok()?
    };
    let mut pairs = match &doc {
        Canon::Null => Vec::new(),
        Canon::Map(_) => match key(&doc, "bets") {
            None => Vec::new(),
            Some(Canon::Map(pairs)) => pairs.clone(),
            Some(_) => return None,
        },
        _ => return None,
    };
    // The scan: a new repo becomes a bet, and a moved one takes its path.
    let found = found_repos(&roots, &want)?;
    let (added, changed) = merge_scan(&mut pairs, &found)?;
    let saved = if changed {
        Some(bets_yaml(&pairs)?)
    } else {
        None
    };
    let today = careerbrew_feed::now()
        .date_naive()
        .format("%Y-%m-%d")
        .to_string();
    let mut bets: Vec<Bet> = Vec::new();
    for (ident, b) in &pairs {
        let Canon::Str(ident) = ident else {
            return None;
        };
        if bets.iter().any(|x| x.id == *ident) || !matches!(b, Canon::Map(_)) {
            return None;
        }
        let state = str_of(key(b, "state"))?.to_owned();
        let path = str_of(key(b, "path"))?.to_owned();
        if !plain_path(&path) && !unexpanded_gone(&path) {
            return None;
        }
        let kind = match key(b, "kind") {
            None => String::new(),
            Some(Canon::Str(k)) => k.clone(),
            Some(_) => return None,
        };
        let decided = match key(b, "decided_readings") {
            None | Some(Canon::Null) => 0,
            Some(value) => usize::try_from(small_int(value)?).ok()?,
        };
        let lack = ready(b);
        let due = reading_due(b, &today)?;
        bets.push(Bet {
            measure_due: due && key(b, "measure").is_some_and(truthy),
            due,
            id: ident.clone(),
            state,
            kind,
            path,
            origin: key(b, "origin").cloned(),
            lack,
            decided,
        });
    }

    let missing = bets.iter().filter(|b| !is_dir(&b.path)).count();

    let days = read_list(&store, &indie.join("days.jsonl"))?;
    let readings = read_list(&store, &indie.join("measures.jsonl"))?;
    for row in &readings {
        // Python indexes readings by bet before filtering to known bets.
        if matches!(key(row, "bet")?, Canon::List(_) | Canon::Map(_)) {
            return None;
        }
    }
    for row in &days {
        str_of(key(row, "bet"))?;
    }
    // `progress`: only whether a target is set shows in the text run.
    let goal_path = indie.join("goal.yaml");
    let goal = if absent(&goal_path) {
        Canon::Map(Vec::new())
    } else {
        store
            .read_yaml(&goal_path, Canon::Map(Vec::new()), false)
            .ok()?
    };
    let goal_set = match &goal {
        Canon::Null => false,
        Canon::Map(_) => match key(&goal, "monthly") {
            None | Some(Canon::Null) => false,
            Some(Canon::Int(_)) => small_int(key(&goal, "monthly")?)? != 0,
            Some(Canon::Float(f)) if f.is_finite() => *f != 0.0,
            Some(_) => return None,
        },
        _ => return None,
    };
    for row in read_list(&store, &indie.join("income.jsonl"))? {
        str_of(key(&row, "month"))?;
        match key(&row, "amount")? {
            Canon::Int(_) => {
                small_int(key(&row, "amount")?)?;
            }
            Canon::Float(f) if f.is_finite() => {}
            _ => return None,
        }
    }

    let zone = careerbrew_feed::local_zone();
    let at = careerbrew_feed::now();
    let day = at.date_naive().format("%Y-%m-%d").to_string();
    let month_ago = days_before(&at, 28, zone)?;
    let total = days.len();
    let mut ranked: Vec<Ranked> = Vec::new();
    for b in &bets {
        let mine: Vec<&Canon> = days
            .iter()
            .filter(|r| str_of(key(r, "bet")) == Some(b.id.as_str()))
            .collect();
        let mut row = Ranked {
            bet: b.id.clone(),
            state: b.state.clone(),
            kind: b.kind.clone(),
            order: 1,
            score: None,
            recent: 0,
            reason: String::new(),
            next: Next::new("none", String::new()),
            rank: 0,
            slot: false,
        };
        let id = &b.id;
        if !is_dir(&b.path) {
            row.order = 5;
            row.reason = "its folder is gone".into();
            row.next = Next::new(
                "decide",
                format!("careerbrew indie decide {id} kill --yes, or restore the folder"),
            );
        } else if b.state == "proposed" {
            row.order = 3;
            row.reason = "no income hypothesis yet: it gets no agent time".into();
            row.next = Next::new("question", format!("owner: say how {id} leads to income (careerbrew indie bet {id} ..., then careerbrew indie decide {id} activate --yes)"));
        } else if b.state == "active" && b.lack == ["measure"] {
            row.recent = outcomes_since(&b.path, &month_ago)?;
            row.reason = "it has no measure command yet: measurement comes first".into();
            let then = if b.due {
                format!(" and careerbrew indie measure {id}")
            } else {
                String::new()
            };
            row.next = Next::new("measure", format!("build a command that prints the metric on its last line, then careerbrew indie bet {id} --measure '<command>'{then}"));
        } else if b.state == "active" && !b.lack.is_empty() {
            row.order = 3;
            row.reason = format!("it lacks {}: it gets no agent time", b.lack.join(", "));
            row.next = Next::new(
                "question",
                format!("owner: complete the bet (careerbrew indie bet {id} ...)"),
            );
        } else if b.state != "active" {
            row.order = 4;
            row.reason = format!("{} by the owner", b.state);
            row.next = Next::new("none", format!("nothing until the owner decides again (careerbrew indie decide {id} persevere --yes)"));
        } else if held(id, b.decided, &readings)? {
            row.order = 2;
            row.reason = "its metric was under the pivot line twice in a row: held".into();
            row.next = Next::new(
                "decide",
                format!("owner: careerbrew indie decide {id} persevere|pivot|kill --yes"),
            );
        } else {
            let recent = outcomes_since(&b.path, &month_ago)?;
            if mine.is_empty() {
                row.reason = format!("not tried yet ({recent} outcome(s) in the last 28 days)");
            } else {
                let mut first: Option<&str> = None;
                for r in &mine {
                    let d = str_of(key(r, "day"))?;
                    let parsed = chrono::NaiveDate::parse_from_str(d, "%Y-%m-%d").ok()?;
                    if parsed.format("%Y-%m-%d").to_string() != d {
                        return None;
                    }
                    if first.is_none_or(|f| d < f) {
                        first = Some(d);
                    }
                }
                let first = chrono::NaiveDate::parse_from_str(first?, "%Y-%m-%d").ok()?;
                let start =
                    careerbrew_memory::memory_sync::local_naive(zone, first.and_hms_opt(0, 0, 0)?)?;
                let got = outcomes_since(&b.path, &start)?;
                let hours: Vec<&Canon> = mine
                    .iter()
                    .map(|r| key(r, "hours"))
                    .collect::<Option<_>>()?;
                let (hours, float) = py_sum(&hours)?;
                let score = session_score(got as f64, hours, mine.len(), total);
                row.score = Some(careerbrew_career::py::round(score, 4));
                let shown = if float {
                    careerbrew_career::py::float_repr(careerbrew_career::py::round(hours, 1))
                } else {
                    format!("{}", hours as i64)
                };
                row.reason = format!(
                    "{got} outcome(s) in {shown} agent-hour(s) over {} session(s)",
                    mine.len()
                );
            }
            row.recent = recent;
            row.next = next_action(&b.path, id, b.origin.as_ref(), red.as_ref())?;
        }
        ranked.push(row);
    }
    ranked.sort_by(|a, b| {
        a.order
            .cmp(&b.order)
            .then(a.score.is_some().cmp(&b.score.is_some()))
            .then(
                b.score
                    .unwrap_or(0.0)
                    .partial_cmp(&a.score.unwrap_or(0.0))
                    .unwrap_or(std::cmp::Ordering::Equal),
            )
            .then(b.recent.cmp(&a.recent))
            .then(a.bet.cmp(&b.bet))
    });
    let (mut slots, mut enablers) = (0i64, 0);
    for (n, r) in ranked.iter_mut().enumerate() {
        r.rank = n + 1;
        if r.order != 1 || slots >= cap {
            continue;
        }
        if r.kind == "enabler" {
            if enablers >= 1 {
                r.reason.push_str("; no slot: at most 1 tool bet a day");
                continue;
            }
            enablers += 1;
        }
        r.slot = true;
        slots += 1;
    }
    let sessions = ranked.iter().filter(|r| r.slot).count();
    let questions = ranked
        .iter()
        .filter(|r| matches!(r.next.kind, "question" | "decide"))
        .count();
    let with_next = ranked.iter().filter(|r| r.next.kind != "none").count();
    let repos = ranked.len();
    let headline = format!("indie day {day}: {sessions} session(s), {questions} question(s) for you, {with_next}/{repos} repos with a next action");

    let goal_json = if json {
        Some(super::rust25::progress(root)?)
    } else {
        None
    };

    // Everything is read: now the writes and events, in Python's order.
    std::fs::create_dir_all(&indie).ok()?;
    if saved.is_some() {
        // Another command can have saved a bet since the read above: the
        // scan goes onto the bets as stored now, under their lock (#1793).
        let _bets = super::rust25::lock_bets(root)?;
        let doc = if absent(&bets_path) {
            Canon::Map(Vec::new())
        } else {
            store
                .read_yaml(&bets_path, Canon::Map(Vec::new()), false)
                .ok()?
        };
        let mut now = match key(&doc, "bets") {
            Some(Canon::Map(pairs)) => pairs.clone(),
            None => Vec::new(),
            Some(_) => return None,
        };
        if merge_scan(&mut now, &found)?.1 {
            store.prepare_write_key().ok()?;
            store.write_text(&bets_path, &bets_yaml(&now)?).ok()?;
        }
    }
    let int = |n: usize| Canon::Int(n.into());
    let _ = careerbrew_feed::emit(
        root,
        "indie.scan",
        vec![
            ("found", int(found.len())),
            ("added", int(added.len())),
            ("missing", int(missing)),
        ],
    );
    let _ = careerbrew_feed::emit(
        root,
        "indie.run",
        vec![
            ("bets", int(repos)),
            ("sessions", int(sessions)),
            ("questions", int(questions)),
            ("added", int(added.len())),
        ],
    );
    if let Some(goal) = goal_json {
        let rows: Vec<String> = ranked
            .iter()
            .map(|r| {
                let path = bets
                    .iter()
                    .find(|b| b.id == r.bet)
                    .map_or("", |b| b.path.as_str());
                let plays = days
                    .iter()
                    .filter(|d| str_of(key(d, "bet")) == Some(r.bet.as_str()))
                    .count();
                let score = r.score.map_or("null".to_owned(), careerbrew_career::py::float_repr);
                format!(
                    "{{\"bet\": {}, \"state\": {}, \"kind\": {}, \"path\": {}, \"plays\": {plays}, \"slot\": {}, \"score\": {score}, \"reason\": {}, \"next\": {}, \"rank\": {}}}",
                    text_json(&r.bet),
                    text_json(&r.state),
                    text_json(&r.kind),
                    text_json(path),
                    r.slot,
                    text_json(&r.reason),
                    r.next.json(),
                    r.rank
                )
            })
            .collect();
        let mut measured: Vec<&str> = bets
            .iter()
            .filter(|b| b.measure_due)
            .map(|b| b.id.as_str())
            .collect();
        measured.sort_unstable();
        let chosen: Vec<&str> = ranked
            .iter()
            .filter(|r| r.slot)
            .map(|r| r.bet.as_str())
            .collect();
        let asked: Vec<&str> = ranked
            .iter()
            .filter(|r| matches!(r.next.kind, "question" | "decide"))
            .map(|r| r.bet.as_str())
            .collect();
        let new: Vec<&str> = added.iter().map(String::as_str).collect();
        let attention: Vec<String> = super::rust28b::day::run::ATTENTION
            .iter()
            .map(|(name, emoji, means)| {
                format!(
                    "{}: {{\"emoji\": {}, \"means\": {}}}",
                    text_json(name),
                    text_json(emoji),
                    text_json(means)
                )
            })
            .collect();
        let contract = format!(
            "{}You are the session for one bet. Work only in its repo and deliver its next action. An outcome is a merged feat, fix or perf change; a plan is not an outcome.",
            super::rust28b::day::run::shared_contract()
        );
        let mut flow = vec![
            "careerbrew peer status --for indie --json: review what /work learned before you start",
            "ask the owner every item in `questions` in one batched ask; a bet with no hypothesis gets no agent time",
            "for each bet in `sessions`: start its agent session with `session_start` (model and effort), careerbrew work session open <bet> --id <id>, title the agent session with its `attention` emoji and the bet (re-title on each state change), then deliver its `next` action in its repo",
        ];
        if !measured.is_empty() {
            flow.push("careerbrew indie measure <bet> for each bet in measure_bets");
        }
        flow.push(
            "careerbrew indie end: record hours and asks, then read careerbrew indie review --json",
        );
        let with_task = ranked.iter().filter(|r| r.next.kind == "task").count();
        return out(format!(
            "{{\"day\": {}, \"goal\": {}, \"cap\": {cap}, \"bets\": [{}], \"measure_bets\": {}, \"sessions\": {}, \"attention\": {{{}}}, \"questions\": {}, \"coverage\": {{\"repos\": {repos}, \"with_next_action\": {with_next}, \"with_task\": {with_task}}}, \"added\": {}, \"contract\": {}, \"session_start\": {start}, \"flow\": {}}}\n",
            text_json(&day),
            goal.trim_end(),
            rows.join(", "),
            texts_json(&measured),
            texts_json(&chosen),
            attention.join(", "),
            texts_json(&asked),
            texts_json(&new),
            text_json(&contract),
            texts_json(&flow)
        ));
    }
    if !pages {
        let mut stdout = String::new();
        for r in &ranked {
            let state = if r.slot { "SESSION" } else { r.state.as_str() };
            stdout.push_str(&format!(
                "  {}. {:<24} {:<9} {} -> {}\n",
                r.rank, r.bet, state, r.reason, r.next.act
            ));
        }
        stdout.push_str(&headline);
        stdout.push('\n');
        return out(stdout);
    }

    let mut done = Vec::new();
    let mut next = Vec::new();
    for b in &ranked {
        let open = format!("careerbrew work session open {}", b.bet);
        if b.slot {
            done.push(Item {
                label: format!("{}. {} gets a session", b.rank, b.bet),
                id: b.bet.clone(),
                evidence: b.reason.clone(),
                command: open.clone(),
                ..Item::default()
            });
            next.push(Item {
                label: format!("{}: {}", b.bet, b.next.act),
                id: format!("next-{}", b.bet),
                command: open,
                ..Item::default()
            });
        } else if matches!(b.next.kind, "question" | "decide") {
            next.push(Item {
                label: format!("You decide: {} ({})", b.bet, b.reason),
                id: format!("ask-{}", b.bet),
                command: b.next.act.clone(),
                ..Item::default()
            });
        } else {
            done.push(Item {
                label: format!("{}. {}", b.rank, b.bet),
                id: b.bet.clone(),
                evidence: b.reason.clone(),
                why: b.reason.clone(),
                command: b.next.act.clone(),
            });
        }
    }
    if !goal_set {
        next.push(Item {
            label: "Set your income target (you type it; it stays encrypted)".into(),
            id: "goal".into(),
            command: "careerbrew indie goal --yes --monthly <amount> --by YYYY-MM-DD".into(),
            ..Item::default()
        });
    }
    next.truncate(MAX_NEXT);
    let counts = [
        ("bets", repos),
        ("with_next_action", with_next),
        ("sessions", sessions),
        ("questions", questions),
    ];
    let page = Page {
        title: format!("Indie day {day}"),
        headline,
        counts,
        done,
        next,
    };
    let folder = root.join("out").join("reports");
    std::fs::create_dir_all(&folder).ok()?;
    let kept = summaries(&folder)?;
    let stamp = careerbrew_feed::now_iso();
    let stamp = stamp.get(..25).filter(|_| stamp.len() == 25)?.to_owned();
    let seq = 1 + kept.iter().map(|s| s.seq).max().unwrap_or(0).max(0);
    let id = new_id(&kept, &folder, &stamp, seq)?;
    let path = folder.join(format!("{id}.html"));
    let html = render(&page, &id, &day);
    let data = summary_json(&page, &stamp, &id, &path.display().to_string(), seq, terms);
    std::fs::write(&path, &html).ok()?;
    std::fs::write(folder.join(format!("{id}.json")), &data).ok()?;
    std::fs::write(folder.join("latest.html"), &html).ok()?;
    std::fs::write(folder.join("latest.json"), &data).ok()?;
    let mine: Vec<&Summary> = kept
        .iter()
        .filter(|s| s.get("run").and_then(Json::as_str) == Some(RUN))
        .collect();
    for old in mine.iter().skip(KEEP_PER_RUN - 1) {
        let Some(old_id) = old.get("id").and_then(Json::as_str) else {
            continue;
        };
        let _ = std::fs::remove_file(folder.join(format!("{old_id}.json")));
        let _ = std::fs::remove_file(folder.join(format!("{old_id}.html")));
    }
    emit_write(ctx, page.done.len(), page.next.len());
    let first = page
        .next
        .first()
        .filter(|n| !n.command.is_empty())
        .map(|n| format!("; next: {}", n.command))
        .unwrap_or_default();
    out(format!(
        "page: {}\n{RUN}: ok: {}; {} done, 0 blocker(s), {} next action(s){first} (agents: careerbrew report latest --json)\n",
        path.display(),
        page.headline,
        page.done.len(),
        page.next.len()
    ))
}

/// `indie.held`: two PIVOT readings in a row since the last decision.
fn held(ident: &str, decided: usize, rows: &[Canon]) -> Option<bool> {
    // A removed reading keeps its place among the bet's rows and counts no more.
    let mine: Vec<&Canon> = rows
        .iter()
        .filter(|r| str_of(key(r, "bet")) == Some(ident))
        .skip(decided)
        .filter(|r| !key(r, "removed").is_some_and(truthy))
        .collect();
    if mine.len() < 2 {
        return Some(false);
    }
    let mut all = true;
    for r in &mine[mine.len() - 2..] {
        let status = key(r, "status")?;
        all &= matches!(status, Canon::Str(s) if s == "PIVOT");
    }
    Some(all)
}

fn out(stdout: String) -> Option<Outcome> {
    Some(Outcome {
        stdout,
        stderr: String::new(),
        code: 0,
        emit_event: true,
    })
}

struct Page {
    title: String,
    headline: String,
    counts: [(&'static str, usize); 4],
    done: Vec<Item>,
    next: Vec<Item>,
}

/// `html.escape(str(x))`.
fn esc(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#x27;"),
            _ => out.push(c),
        }
    }
    out
}

/// `report._words` of the run's own day: "Fri Nov 20".
fn words(text: &str, day: &str) -> String {
    let Ok(d) = chrono::NaiveDate::parse_from_str(day, "%Y-%m-%d") else {
        return text.to_owned();
    };
    text.replace(day, &format!("{} {}", d.format("%a %b"), d.format("%-d")))
}

/// `report._when` of the run's own time: "Fri Nov 20, 09:00".
fn when() -> String {
    let t = careerbrew_feed::now();
    format!(
        "{} {}, {}",
        t.format("%a %b"),
        t.format("%-d"),
        t.format("%H:%M")
    )
}

/// `report._item_html`.
fn item_html(it: &Item, label: &str) -> String {
    let mut out = format!("<li>{}", esc(&it.label));
    if !it.evidence.is_empty() {
        out.push_str(&format!(
            "<div class=\"muted small\">{}</div>",
            esc(&it.evidence)
        ));
    }
    if !it.why.is_empty() {
        out.push_str(&format!(
            "<div><span class=\"muted\">Why:</span> {}</div>",
            esc(&it.why)
        ));
    }
    if !it.command.is_empty() {
        out.push_str(&format!(
            "<div class=\"fix\"><b>{label}:</b> <code>{}</code></div>",
            esc(&it.command)
        ));
    }
    out.push_str("</li>");
    out
}

/// `report._section`.
fn section(title: &str, kind: &str, items: &[Item], empty: &str) -> String {
    let body = if items.is_empty() {
        format!("<p class=\"empty\">{}</p>", esc(empty))
    } else {
        let (tag, label) = match kind {
            "next" => ("ol", "Run"),
            "done" => ("ul", "Ran"),
            _ => ("ul", "Fix"),
        };
        let lis: String = items.iter().map(|it| item_html(it, label)).collect();
        format!("<{tag} class=\"items\">{lis}</{tag}>")
    };
    format!(
        "<section class=\"{kind}\" aria-labelledby=\"h-{kind}\"><h2 id=\"h-{kind}\">{} <span class=\"count\">({})</span></h2>{body}</section>",
        esc(title),
        items.len()
    )
}

/// `report.render` of a run with no table, blocker or log.
fn render(page: &Page, id: &str, day: &str) -> String {
    let kpis: String = page
        .counts
        .iter()
        .map(|(k, v)| format!("<li><b>{v}</b>{}</li>", esc(&k.replace('_', " "))))
        .collect();
    let jump = format!(
        "<a href=\"#h-blockers\">Blockers (0)</a> · <a href=\"#h-next\">Next ({})</a> · <a href=\"#h-done\">Done ({})</a>",
        page.next.len(),
        page.done.len()
    );
    let title = esc(&words(&page.title, day));
    let mut html = String::new();
    html.push_str("<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">");
    html.push_str(&format!(
        "<title>{title}</title><style>{}</style></head><body><main>",
        super::rust28e2::CSS
    ));
    html.push_str(&format!(
        "<h1>{title}</h1><p class=\"muted small\">{} · run <code>{}</code></p>",
        esc(&when()),
        esc(id)
    ));
    html.push_str("<p class=\"status status-ok\" role=\"status\"><strong>Verdict:</strong> OK: nothing blocks</p>");
    html.push_str(&format!(
        "<p class=\"headline\">{}</p>",
        esc(&words(&page.headline, day))
    ));
    html.push_str(&format!("<p class=\"small jump\">{jump}</p>"));
    html.push_str(&format!("<ul class=\"kpis\">{kpis}</ul>"));
    html.push_str(&section("Blockers", "blockers", &[], "No blockers."));
    html.push_str(&section("Next", "next", &page.next, "Nothing to do next."));
    html.push_str(&section(
        "Done",
        "done",
        &page.done,
        "Nothing finished in this run.",
    ));
    html.push_str(&format!(
        "<section class=\"commands\" aria-labelledby=\"h-commands\"><h2 id=\"h-commands\">Commands run</h2><ul class=\"items\"><li><code>{}</code></li></ul></section>",
        esc(COMMAND)
    ));
    html.push_str(&format!(
        "<footer><p>Holds your own data. It stays on this machine: open it with <code>careerbrew open --report latest</code>; do not publish it.</p><p>Agents: <code>careerbrew report latest --json</code> gives the counts, ids, statuses, and commands, with no page text. careerbrew {}.</p></footer>",
        esc(crate::events::version())
    ));
    html.push_str("</main></body></html>");
    html
}

/// `json.dumps({**summary(r, page), "seq": seq}, indent=1, sort_keys=True)`.
fn summary_json(page: &Page, at: &str, id: &str, path: &str, seq: i64, terms: &[String]) -> String {
    let s = |text: &str| super::unowned::clean_summary(text, terms);
    let mut counts: Vec<(String, Json)> = page
        .counts
        .iter()
        .map(|(k, v)| ((*k).to_owned(), Json::Number(v.to_string())))
        .collect();
    counts.sort_by(|a, b| a.0.cmp(&b.0));
    let done = page
        .done
        .iter()
        .map(|it| {
            Json::Object(vec![
                ("command".into(), s(&it.command)),
                ("evidence".into(), s(&it.evidence)),
                ("id".into(), s(&it.id)),
                ("label".into(), s(&it.label)),
            ])
        })
        .collect();
    let next = page
        .next
        .iter()
        .map(|it| {
            Json::Object(vec![
                ("command".into(), s(&it.command)),
                ("id".into(), s(&it.id)),
                ("label".into(), s(&it.label)),
            ])
        })
        .collect();
    let pairs = vec![
        ("at".to_owned(), Json::Str(at.to_owned())),
        ("blockers".to_owned(), Json::Array(Vec::new())),
        ("commands".to_owned(), Json::Array(vec![s(COMMAND)])),
        ("counts".to_owned(), Json::Object(counts)),
        ("done".to_owned(), Json::Array(done)),
        ("headline".to_owned(), s(&page.headline)),
        ("id".to_owned(), Json::Str(id.to_owned())),
        ("next".to_owned(), Json::Array(next)),
        ("page".to_owned(), Json::Str(path.to_owned())),
        ("personal".to_owned(), Json::Bool(true)),
        ("run".to_owned(), Json::Str(RUN.to_owned())),
        ("seq".to_owned(), Json::Number(seq.to_string())),
        ("status".to_owned(), Json::Str("ok".to_owned())),
        ("title".to_owned(), s(&page.title)),
    ];
    crate::render::py_dumps(&Json::Object(pairs))
}

/// `report._new_id`.
fn new_id(kept: &[Summary], folder: &Path, at: &str, seq: i64) -> Option<String> {
    let digits: String = at.chars().take(19).filter(char::is_ascii_digit).collect();
    if digits.len() != 14 {
        return None;
    }
    let base = format!("{RUN}-{}-{}", &digits[..8], &digits[8..14]);
    let prefix = format!("{base}-");
    let same = kept.iter().any(|s| {
        s.get("id")
            .and_then(Json::as_str)
            .is_some_and(|id| id == base || id.starts_with(&prefix))
    });
    Some(if same || folder.join(format!("{base}.html")).exists() {
        format!("{base}-{seq}")
    } else {
        base
    })
}

/// The `report.write` event row, keys sorted as `json.dumps` sorts them.
fn emit_write(ctx: &Ctx, done: usize, next: usize) {
    if !ctx.env.caps.events_on {
        return;
    }
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let mut line = format!(
        "{{\"blockers\": 0, \"command\": \"{RUN}\", \"done\": {done}, \"event\": \"report.write\", \"next\": {next}, \"status\": \"ok\", \"ts\": "
    );
    crate::render::py_string(&crate::events::stamp(secs), &mut line);
    line.push_str(", \"v\": ");
    crate::render::py_string(crate::events::version(), &mut line);
    line.push_str("}\n");
    let logs = ctx.root.join("logs");
    if std::fs::create_dir_all(&logs).is_err() {
        return;
    }
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(logs.join("events.jsonl"))
    {
        let _ = file.write_all(line.as_bytes());
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_red_search_reads_only_my_open_failures_in_the_remote_repo() {
        for (origin, repo) in [
            ("git@github.com:example/alpha.git", "example/alpha"),
            ("https://github.com/example/other.git", "example/other"),
        ] {
            let (name, query) = super::red_query(origin).unwrap();
            assert_eq!(name, repo);
            assert_eq!(
                query,
                format!("repo:{repo} is:pr is:open author:@me status:failure sort:created-asc")
            );
        }
        assert!(super::red_query("https://example.com/example/alpha.git").is_none());
    }

    #[test]
    fn the_built_search_is_the_one_sent() {
        let pr = serde_json::json!({"number": 8, "state": "OPEN", "viewerDidAuthor": true,
            "repository": {"nameWithOwner": "example/alpha"},
            "commits": {"nodes": [{"commit": {"statusCheckRollup": {"state": "FAILURE"}}}]}});
        let mut sent = Vec::new();
        let number = super::red_number("git@github.com:example/alpha.git", |body| {
            sent.push(body["variables"]["filter"].clone());
            Some(serde_json::json!({"data": {"search": {"nodes": [pr]}}}))
        });
        assert_eq!(number, Some(8));
        assert_eq!(
            sent,
            ["repo:example/alpha is:pr is:open author:@me status:failure sort:created-asc"]
        );
    }
}
