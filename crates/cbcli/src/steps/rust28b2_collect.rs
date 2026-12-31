//! rust-28: the usual `work collect` run (`cmd_work_collect` with
//! `evidence.collect`, `memory_sync.sync_out`, `runs.work_collect` and
//! `report.finish`). Served in a plain-text or sealed home.
//! Its sources are the maps of `work/sources.yaml` and then
//! `work/connectors.yaml`: `kind: gh` and `kind: git` run as `collect_gh`
//! and `collect_git` do (with the `store.cached` entry), a `kind: command`
//! source records the error `collect_command` raises for a user source with
//! no plugin of that name, and kinds `collect` skips are skipped. The work
//! feed's own evidence rows (`feed.evidence_items`) come after them. The
//! rows go through `store.upsert_jsonl` (the vault store's port of it), a
//! failing or missing tool is a source error, and the project memory notes
//! are written (or removed) by `careerbrew_memory::memory_sync::sync_out`.
//! The run ends with the run page (or, with `run_pages` off, the evidence,
//! source error and project memory lines). Every printed line, source error
//! and summary field goes through `privacy.redact` with the terms of
//! `sensitive-terms.txt`, `profile.yaml` and the installed plugins' terms
//! files, as Python's do.
//!
//! rust-29a: a home with installed company plugins is served too
//! (`careerbrew_setup::redaction`): each plugin's `evidence_sources` files
//! add their `gh` and `git` sources after the user's, with the plugin's
//! `origin` on each row, and a plugin policy with `agent_may_read_business`
//! lets business text show as a terminal does (`cli.may_show_business`).
//!
//! A connector source (`github`, `jira`, `slack`, `gdocs`, `zoom`, `outlook`,
//! `pagerduty`) runs as `connectors.run` does since rust-29b
//! (`rust29b_connectors`); Slack and PagerDuty only with no feed rules or
//! feed marks, and a team roster that reads cleanly.
//!
//! It refuses (exit 64, Python runs it) for a connector step that module
//! refuses (an `outlook` device sign-in among them), an installed plugin (its sources, policy and
//! `command` runs), a tool answer that is not UTF-8 or not JSON Python
//! reads, and a stored row or input Python raises on before any write, or
//! could compare or write back another way.
use super::rust14::{get, read_yaml};
use super::rust16::pin_clock;
use super::rust28b2::absent;
use super::rust28c::{emit, F};
use super::rust29b_connectors::Ev;
use super::unowned::{summaries_with_seq, Summary};
use super::Ctx;
use crate::registry::Json;
use crate::Outcome;
use careerbrew_vault::canon::Canon;
use serde_json::Value;
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const RUN: &str = "work-collect";
const TITLE: &str = "Evidence collect";
const COMMAND: &str = "careerbrew work collect";
const KEEP_PER_RUN: usize = 20;

/// Python's report writer sorts the summaries by int(seq).
fn saved_report_seq(value: &Json) -> Option<i64> {
    match value {
        Json::Number(text) if text.contains('.') => {
            let number: f64 = text.parse().ok()?;
            let min = i64::MIN as f64;
            (min..-min).contains(&number).then_some(number as i64)
        }
        Json::Number(text) => text.parse().ok(),
        Json::Str(text) => careerbrew_policy::text::strip(text).parse().ok(),
        Json::Bool(value) => Some(i64::from(*value)),
        _ => None,
    }
}

/// The key in the source totals for when their reads ended. No source has it.
const TOTALS_READ: &str = "@read";

/// `evidence.VERSION_FIELDS`.
const VERSION_FIELDS: &[&str] = &[
    "kind",
    "title",
    "draft",
    "state",
    "merged_at",
    "feed_source",
];

/// `connectors.KINDS` and `command`, the other kinds `collect` runs.
const RUN_KINDS: &[&str] = &[
    "command",
    "github",
    "jira",
    "slack",
    "gdocs",
    "zoom",
    "outlook",
    "pagerduty",
];

/// `evidence.KIND_TAGS`.
const KIND_TAGS: &[(&str, &[&str])] = &[
    ("fix", &["quality"]),
    ("feat", &["delivery"]),
    ("perf", &["quality", "impact"]),
    ("refactor", &["quality"]),
    ("docs", &["communication"]),
    ("test", &["quality"]),
    ("ci", &["tooling"]),
    ("chore", &[]),
];

/// The words `tags_for` looks for, and the tag each adds.
const WORD_TAGS: &[(&str, &str)] = &[
    ("incident", "ownership"),
    ("mentor", "leadership"),
    ("design", "design"),
    ("rfc", "design"),
    ("migrat", "impact"),
    ("latency", "impact"),
    ("review", "collaboration"),
];

/// `memory_sync.NOTE_DAYS`.
const NOTE_DAYS: i64 = 7;

/// `evidence.tags_for`.
pub(super) fn tags_for(title: &str) -> Vec<String> {
    let low = title.to_lowercase();
    let head = low
        .split(':')
        .next()
        .unwrap_or("")
        .split('(')
        .next()
        .unwrap_or("");
    let head = py_strip(head);
    let mut tags: Vec<String> = KIND_TAGS
        .iter()
        .find(|(kind, _)| *kind == head)
        .map(|(_, tags)| tags.iter().map(|t| (*t).to_owned()).collect())
        .unwrap_or_default();
    for (word, tag) in WORD_TAGS {
        if low.contains(word) {
            tags.push((*tag).to_owned());
        }
    }
    tags.sort();
    tags.dedup();
    tags
}

/// Characters where Python's `str.splitlines` or `str.strip` and the Rust
/// line split or trim used here could disagree.
fn odd_text(text: &str) -> bool {
    text.contains([
        '\r', '\u{0b}', '\u{0c}', '\u{1c}', '\u{1d}', '\u{1e}', '\u{1f}', '\u{85}', '\u{2028}',
        '\u{2029}',
    ])
}

/// `str.isspace`: Rust's whitespace and U+001C..U+001F.
pub(super) fn py_space(c: char) -> bool {
    c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c)
}

/// What `subprocess.run(..., text=True)` reads: `\r\n` and `\r` become `\n`.
pub(super) fn universal(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\r', "\n")
}

/// The line ends of `str.splitlines` in text `universal` read (no `\r`
/// is left). An empty last part is harmless to every caller here.
const LINE_ENDS: [char; 9] = [
    '\n', '\u{0b}', '\u{0c}', '\u{1c}', '\u{1d}', '\u{1e}', '\u{85}', '\u{2028}', '\u{2029}',
];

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

/// `print(privacy.redact(text))`.
fn say(text: &str, terms: &[String]) -> String {
    format!("{}\n", careerbrew_policy::outputs::redact(text, terms))
}

/// The inputs this run may read beyond those `rust14::inputs_ok` allows: a
/// `profile.yaml` and a `sensitive-terms.txt` whose text the term reader
/// splits and trims as Python does.
pub(super) fn own_inputs_ok(ctx: &Ctx) -> bool {
    let Ok(context) = careerbrew_vault::transfer::Context::from_env() else {
        return false;
    };
    if !super::rust14::event_version_ok()
        || !super::rust14::pinned_clock_ok()
        || !super::rust14::zone_ok(&ctx.root)
    {
        return false;
    }
    let store = context.store();
    for name in ["sensitive-terms.txt", "profile.yaml"] {
        let path = ctx.root.join(name);
        match std::fs::symlink_metadata(&path) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Ok(meta) if meta.is_file() => {}
            _ => return false,
        }
        let Ok(Some(text)) = store.read_text(&path, None, false) else {
            return false;
        };
        if odd_text(&text) {
            return false;
        }
    }
    true
}

/// One `gh` source: its `--author`, `--limit` and `GH_HOST` values.
pub(super) struct Source {
    origin: String,
    pub(super) author: String,
    pub(super) limit: String,
    pub(super) host: Option<String>,
}

/// One `git` source: `str(repo)`, `repo.name` and its author emails.
struct GitSource {
    origin: String,
    repo: String,
    name: String,
    authors: Authors,
    /// `expanduser` found no home folder for `~user`: the source fails.
    no_home: bool,
}

/// `src.get("authors") or []`: Python asks `email not in authors`, so a text
/// takes each email that is part of it.
enum Authors {
    Listed(Vec<Canon>),
    Text(String),
    /// A map with entries: Python asks its keys.
    Keys(Vec<(Canon, Canon)>),
}

impl Authors {
    fn takes(&self, email: &str) -> bool {
        match self {
            Self::Listed(items) => {
                items.is_empty()
                    || items
                        .iter()
                        .any(|item| matches!(item, Canon::Str(text) if text == email))
            }
            Self::Text(text) => text.contains(email),
            Self::Keys(pairs) => pairs
                .iter()
                .any(|(key, _)| matches!(key, Canon::Str(text) if text == email)),
        }
    }

    /// The value as the cache name holds it.
    fn key(&self) -> Canon {
        match self {
            Self::Listed(items) => Canon::List(items.clone()),
            Self::Text(text) => Canon::Str(text.clone()),
            Self::Keys(pairs) => Canon::Map(pairs.clone()),
        }
    }
}

/// The root and the parts of `Path(raw)`.
fn path_parts(raw: &str) -> (&'static str, Vec<String>) {
    let root = if raw.starts_with("//") && !raw.starts_with("///") {
        "//"
    } else if raw.starts_with('/') {
        "/"
    } else {
        ""
    };
    let parts = raw
        .split('/')
        .filter(|part| !part.is_empty() && *part != ".")
        .map(str::to_owned)
        .collect();
    (root, parts)
}

/// `pwd.getpwnam(name).pw_dir`, or Some(None) for an unknown user. None when
/// the lookup fails or the folder is not UTF-8.
fn user_home(name: &str) -> Option<Option<String>> {
    let name = std::ffi::CString::new(name).ok()?;
    let mut entry = std::mem::MaybeUninit::<libc::passwd>::uninit();
    let mut buffer = vec![0 as libc::c_char; 1 << 16];
    let mut found = std::ptr::null_mut();
    // SAFETY: every pointer is valid for the call, and `buffer` outlives
    // the strings that `found` points to.
    let code = unsafe {
        libc::getpwnam_r(
            name.as_ptr(),
            entry.as_mut_ptr(),
            buffer.as_mut_ptr(),
            buffer.len(),
            &mut found,
        )
    };
    if found.is_null() {
        return (code == 0).then_some(None);
    }
    // SAFETY: `found` is not null, so `entry` holds a NUL-ended `pw_dir`.
    let folder = unsafe { std::ffi::CStr::from_ptr((*found).pw_dir) };
    Some(Some(folder.to_str().ok()?.to_owned()))
}

/// A source this port runs, in file order.
enum Want {
    Invalid(&'static str),
    FieldError(&'static str),
    Gh(Source),
    Git(GitSource),
    Command(CommandSource),
    /// A connector (rust-29b): its kind and its settings or failure reason.
    Connector(String, Result<Canon, String>),
}

struct CommandSource {
    origin: String,
    argv: Option<Vec<String>>,
    root: PathBuf,
}

fn command_source(
    item: &Canon,
    origin: &str,
    plugins: &[careerbrew_setup::plugins::Installed],
) -> Option<CommandSource> {
    let name = origin.split_once(':').map_or(origin, |(_, name)| name);
    let plugin = plugins.iter().find(|plugin| plugin.name == name);
    let origin = origin.to_owned();
    let Some(plugin) = plugin else {
        return Some(CommandSource {
            origin,
            argv: None,
            root: PathBuf::new(),
        });
    };
    let argv = if careerbrew_setup::redaction::exec_allowed(plugin)? {
        let Canon::Str(command) = get(item, "run")? else {
            return None;
        };
        let argv = shlex::split(command)?;
        if argv.first().is_none_or(String::is_empty) {
            return None;
        }
        Some(argv)
    } else {
        None
    };
    Some(CommandSource {
        origin,
        argv,
        root: plugin.root.clone(),
    })
}

fn collect_command(src: &CommandSource, changed: &mut bool) -> Result<Vec<Canon>, String> {
    let Some(argv) = &src.argv else {
        return Err(format!(
            "command sources from {} need `careerbrew plugin add <src> --allow-exec`",
            src.origin
        ));
    };
    // A plugin command can write files on its own. Never repeat it through
    // the Python launcher, even when the command returns invalid data.
    *changed = true;
    let mut command = Command::new(&argv[0]);
    command
        .args(&argv[1..])
        .current_dir(&src.root)
        .stdin(Stdio::inherit())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let (status, bytes) = crate::review_inventory::capture_bounded(
        command,
        std::time::Instant::now() + std::time::Duration::from_secs(120),
        false,
        careerbrew_sources::http::MAX_RESPONSE_BYTES as usize,
    )
    .map_err(|error| format!("plugin command failed: {error}"))?;
    if !status.success() {
        use std::os::unix::process::ExitStatusExt;
        let code = status
            .code()
            .or_else(|| status.signal().map(|signal| -signal))
            .unwrap_or(1);
        return Err(format!("plugin command failed: exit {code}"));
    }
    let text = String::from_utf8(bytes).map_err(|_| "plugin command output is not UTF-8")?;
    let name = src
        .origin
        .split_once(':')
        .map_or(src.origin.as_str(), |(_, name)| name);
    let mut rows = Vec::new();
    for line in universal(&text)
        .lines()
        .filter(|line| !line.trim().is_empty())
    {
        let mut row = careerbrew_vault::json_yaml::json_read(line)
            .map_err(|_| "plugin command output is not valid JSON")?;
        let id = match get(&row, "id") {
            Some(Canon::Str(id)) => id.clone(),
            Some(Canon::Int(id)) => id.to_string(),
            _ => return Err(key_error("id")),
        };
        let title = match get(&row, "title") {
            Some(Canon::Str(title)) => title.as_str(),
            None => "",
            // Python's `tags_for` raises on it: no such row may be stored.
            Some(_) => return Err("plugin command row title must be text".into()),
        };
        let mut tags: std::collections::BTreeSet<String> = tags_for(title).into_iter().collect();
        match get(&row, "tags") {
            None => {}
            Some(Canon::List(values)) => {
                for value in values {
                    let Canon::Str(tag) = value else {
                        return Err("plugin command tags must be text".into());
                    };
                    tags.insert(tag.clone());
                }
            }
            // Python's `set()` raises on a number: no such row may be stored.
            Some(_) => return Err("plugin command row tags must be a list".into()),
        }
        let Canon::Map(fields) = &mut row else {
            return Err("plugin command row is not an object".into());
        };
        use careerbrew_vault::canon::insert;
        if !fields
            .iter()
            .any(|(key, _)| *key == Canon::Str("kind".into()))
        {
            fields.push((Canon::Str("kind".into()), Canon::Str("external".into())));
        }
        insert(
            fields,
            Canon::Str("id".into()),
            Canon::Str(format!("{name}:{id}")),
        );
        insert(
            fields,
            Canon::Str("tags".into()),
            Canon::List(tags.into_iter().map(Canon::Str).collect()),
        );
        insert(
            fields,
            Canon::Str("origin".into()),
            Canon::Str(src.origin.clone()),
        );
        rows.push(row);
    }
    Ok(rows)
}

pub(super) fn source(item: &Canon, origin: &str) -> Option<Source> {
    let author = match get(item, "author") {
        None => "@me".to_owned(),
        Some(Canon::Str(text)) => text.clone(),
        Some(_) => return None,
    };
    // collect_gh passes str(limit) as a single argv element, even for a list.
    let limit = match get(item, "limit") {
        None => "200".into(),
        Some(Canon::Date(date)) => date.clone(),
        Some(Canon::DateTime(stamp)) => stamp.replacen('T', " ", 1),
        Some(value) => super::rust05::py_str(value)?,
    };
    let host = match get(item, "host") {
        None | Some(Canon::Null) | Some(Canon::Bool(false)) => None,
        Some(Canon::Str(text)) if text.is_empty() => None,
        Some(Canon::Str(text)) => Some(text.clone()),
        Some(_) => return None,
    };
    if author.contains('\0')
        || limit.contains('\0')
        || host.as_ref().is_some_and(|h| h.contains('\0'))
    {
        return None;
    }
    Some(Source {
        origin: origin.to_owned(),
        author,
        limit,
        host,
    })
}

/// `Path(src["path"]).expanduser()` and `src.get("authors") or []`; None
/// for no path text, or authors that Python cannot ask (a number, a date).
/// Also None for a map with a key that is not text: it has no cache name.
fn git_source(item: &Canon, origin: &str) -> Option<GitSource> {
    let Some(Canon::Str(raw)) = get(item, "path") else {
        return None;
    };
    if raw.contains('\0') {
        return None;
    }
    let (mut root, mut parts) = path_parts(raw);
    let mut no_home = false;
    let tilde = parts.first().and_then(|first| first.strip_prefix('~'));
    if let (true, Some(user)) = (root.is_empty(), tilde) {
        let folder = if user.is_empty() {
            Some(std::env::var("HOME").ok()?)
        } else {
            user_home(user)?
        };
        match folder {
            Some(folder) => {
                let folder = folder.trim_end_matches('/');
                let (top, mut inner) = path_parts(if folder.is_empty() { "/" } else { folder });
                inner.extend(parts.drain(1..));
                (root, parts) = (top, inner);
            }
            None => no_home = true,
        }
    }
    let name = parts.last().cloned().unwrap_or_default();
    let repo = match (root, parts.join("/")) {
        ("", joined) if joined.is_empty() => ".".to_owned(),
        (root, joined) => format!("{root}{joined}"),
    };
    let authors = match get(item, "authors") {
        None | Some(Canon::Null | Canon::Bool(false)) => Authors::Listed(Vec::new()),
        Some(Canon::Int(n)) if n.to_string() == "0" => Authors::Listed(Vec::new()),
        Some(Canon::Float(n)) if *n == 0.0 => Authors::Listed(Vec::new()),
        Some(Canon::Map(pairs)) if pairs.is_empty() => Authors::Listed(Vec::new()),
        Some(Canon::Str(text)) if text.is_empty() => Authors::Listed(Vec::new()),
        Some(Canon::Str(text)) => Authors::Text(text.clone()),
        Some(Canon::List(items)) => Authors::Listed(items.clone()),
        Some(Canon::Map(pairs)) => Authors::Keys(pairs.clone()),
        Some(_) => return None,
    };
    // The cache name needs a text key in every map. Said here, before any
    // source has run a command or sent a request.
    careerbrew_vault::helpers::digest(&[authors.key()]).ok()?;
    Some(GitSource {
        origin: origin.to_owned(),
        repo,
        name,
        authors,
        no_home,
    })
}

/// True when a JSON value holds a number Python reads as a float.
pub(super) fn json_float(value: &Value) -> bool {
    match value {
        Value::Number(n) => {
            let text = n.to_string();
            text.contains(['.', 'e', 'E'])
                || text == "-0"
                || (n.as_i64().is_none() && n.as_u64().is_none())
        }
        Value::Array(items) => items.iter().any(json_float),
        Value::Object(map) => map.values().any(json_float),
        _ => false,
    }
}

/// A JSON value as the row Python stores; None for a float.
fn canon_of(value: &Value) -> Option<Canon> {
    (!json_float(value)).then(|| careerbrew_setup::value::to_canon(value))
}

/// `f"{value}"` of a JSON value; None for one this port does not spell.
pub(super) fn py_format(value: &Value) -> Option<String> {
    match value {
        Value::String(text) => Some(text.clone()),
        Value::Number(_) if !json_float(value) => Some(value.to_string()),
        Value::Bool(true) => Some("True".to_owned()),
        Value::Bool(false) => Some("False".to_owned()),
        Value::Null => Some("None".to_owned()),
        _ => None,
    }
}

/// `str(KeyError(key))`, the text Python records for a missing field.
pub(super) fn key_error(key: &str) -> String {
    format!("'{key}'")
}

/// The spawn error Python records for a tool that is not on `PATH`.
pub(super) fn spawn_error(tool: &str, error: &std::io::Error) -> Option<String> {
    (error.kind() == std::io::ErrorKind::NotFound)
        .then(|| format!("[Errno 2] No such file or directory: '{tool}'"))
}

/// `collect_gh` for one source: Ok(rows), or Err(the error text Python
/// records) for a failing or missing `gh`. None refuses.
/// `watching`: a watcher turn counts an answer that is not JSON, as Python
/// does; `work collect` shows Python's sentence, so it hands over.
fn collect_gh(
    src: &Source,
    watching: bool,
    terms: &[String],
) -> Option<Result<Vec<Canon>, String>> {
    let mut cmd = Command::new("gh");
    cmd.args([
        "search",
        "prs",
        "--author",
        src.author.as_str(),
        "--limit",
        src.limit.as_str(),
        "--json",
        "number,title,url,createdAt,closedAt,state,repository,isDraft",
    ])
    .stdin(Stdio::inherit());
    if let Some(host) = &src.host {
        cmd.env("GH_HOST", host);
    }
    let output = match cmd.output() {
        Ok(output) => output,
        Err(error) => return Some(Err(spawn_error("gh", &error)?)),
    };
    let stdout = universal(&String::from_utf8(output.stdout).ok()?);
    let stderr = universal(&String::from_utf8(output.stderr).ok()?);
    // A signal is a negative return code: a failure too.
    if !output.status.success() {
        let tail = careerbrew_policy::outputs::cut(py_strip(&stderr), 160, terms);
        return Some(Err(format!(
            "gh failed (fix: run `gh auth status`): {tail}"
        )));
    }
    let parsed: Value = if stdout.is_empty() {
        Value::Array(Vec::new())
    } else {
        match serde_json::from_str(&stdout) {
            Ok(value) => value,
            // Python also reads these; `gh` never prints them.
            Err(_)
                if ["NaN", "Infinity", "\\u"]
                    .iter()
                    .any(|t| stdout.contains(t)) =>
            {
                return None
            }
            Err(_) if watching => return Some(Err("gh: not JSON".to_owned())),
            Err(_) => return None,
        }
    };
    let mut rows = Vec::new();
    for pr in parsed.as_array()? {
        let pr = pr.as_object()?;
        let repo = match pr.get("repository") {
            None | Some(Value::Null) | Some(Value::Bool(false)) => String::new(),
            Some(Value::String(s)) if s.is_empty() => String::new(),
            Some(Value::Array(a)) if a.is_empty() => String::new(),
            Some(Value::Object(o)) => match o.get("nameWithOwner") {
                None => String::new(),
                Some(Value::String(s)) => s.clone(),
                Some(_) => return None,
            },
            Some(_) => return None,
        };
        // The fields in the order Python's dict literal reads them; a
        // missing one is a `KeyError` it records as the source's error.
        let Some(number) = pr.get("number") else {
            return Some(Err(key_error("number")));
        };
        let number = py_format(number)?;
        let Some(title) = pr.get("title") else {
            return Some(Err(key_error("title")));
        };
        let Some(url) = pr.get("url") else {
            return Some(Err(key_error("url")));
        };
        let Some(at) = pr.get("createdAt") else {
            return Some(Err(key_error("createdAt")));
        };
        // `tags_for` of a title that is no string raises outside the catch.
        let Value::String(title) = title else {
            return None;
        };
        let title = title.clone();
        let url = canon_of(url)?;
        let at = canon_of(at)?;
        let state = canon_of(pr.get("state").unwrap_or(&Value::Null))?;
        let draft = matches!(pr.get("isDraft"), Some(Value::Bool(true)));
        let tags = tags_for(&title).into_iter().map(Canon::Str).collect();
        let pairs = vec![
            ("id", Canon::Str(format!("pr:{repo}#{number}"))),
            ("kind", Canon::Str("pr".to_owned())),
            ("repo", Canon::Str(repo)),
            ("title", Canon::Str(title)),
            ("url", url),
            ("at", at),
            ("state", state),
            ("draft", Canon::Bool(draft)),
            ("tags", Canon::List(tags)),
            ("origin", Canon::Str(src.origin.clone())),
        ];
        rows.push(map(pairs));
    }
    Some(Ok(rows))
}

fn map(pairs: Vec<(&str, Canon)>) -> Canon {
    Canon::Map(
        pairs
            .into_iter()
            .map(|(k, v)| (Canon::Str(k.to_owned()), v))
            .collect(),
    )
}

/// `it[key] = value`: replaced in place, else added last.
fn set(pairs: &mut Vec<(Canon, Canon)>, key: &str, value: Canon) {
    match pairs
        .iter_mut()
        .find(|(k, _)| matches!(k, Canon::Str(name) if name == key))
    {
        Some((_, slot)) => *slot = value,
        None => pairs.push((Canon::Str(key.to_owned()), value)),
    }
}

/// Python's decode of such output raises a `ValueError` whose text this does
/// not spell: a turn only counts it, and `work collect` hands over.
const NOT_UTF8: &str = "not UTF-8";

/// `evidence._git`: Ok(stdout), or Err(the error text Python records) for a
/// failing or missing `git`. None refuses.
fn run_git(repo: &str, args: &[&str]) -> Option<Result<String, String>> {
    let output = match Command::new("git")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .arg("-C")
        .arg(repo)
        .args(args)
        .stdin(Stdio::inherit())
        .output()
    {
        Ok(output) => output,
        Err(error) => return Some(Err(spawn_error("git", &error)?)),
    };
    let (Ok(stdout), Ok(stderr)) = (
        String::from_utf8(output.stdout),
        String::from_utf8(output.stderr),
    ) else {
        return Some(Err(NOT_UTF8.to_owned()));
    };
    let (stdout, stderr) = (universal(&stdout), universal(&stderr));
    if !output.status.success() {
        // No cut here: the caller hides the terms, then cuts the line at 200.
        let tail = py_strip(&stderr);
        return Some(Err(format!(
            "git failed in a configured repo (fix: check the path in work/sources.yaml): {tail}"
        )));
    }
    Some(Ok(stdout))
}

/// `int(x) if x.isdigit() else 0`; None for text Python could read as
/// other digits.
fn count(text: &str) -> Option<i64> {
    if !text.is_ascii() {
        return None;
    }
    if !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit()) {
        text.parse().ok()
    } else {
        Some(0)
    }
}

/// The `read()` inside `collect_git`: one row per commit by a wanted
/// author, with its `--numstat` totals, or Err(the `ValueError` text) for
/// a header line with too few fields. None refuses.
fn parse_log(out: &str, name: &str, authors: &Authors) -> Option<Result<Vec<Canon>, String>> {
    struct Commit {
        id: String,
        title: String,
        at: String,
        added: i64,
        deleted: i64,
        files: i64,
    }
    let mut commits: Vec<Commit> = Vec::new();
    let mut current = false;
    for line in out.split(LINE_ENDS) {
        if line.contains('\u{1f}') {
            let parts: Vec<&str> = line.splitn(4, '\u{1f}').collect();
            // Fewer fields raise a `ValueError` Python records as a source error.
            let &[sha, when, email, subject] = parts.as_slice() else {
                return Some(Err(format!(
                    "not enough values to unpack (expected 4, got {})",
                    parts.len()
                )));
            };
            current = false;
            if !authors.takes(email) {
                continue;
            }
            let short: String = sha.chars().take(12).collect();
            commits.push(Commit {
                id: format!("git:{name}:{short}"),
                title: subject.to_owned(),
                at: when.to_owned(),
                added: 0,
                deleted: 0,
                files: 0,
            });
            current = true;
        } else if current && !py_strip(line).is_empty() {
            let parts: Vec<&str> = line.split('\t').collect();
            if let &[added, deleted, _] = parts.as_slice() {
                let commit = commits.last_mut()?;
                commit.added = commit.added.checked_add(count(added)?)?;
                commit.deleted = commit.deleted.checked_add(count(deleted)?)?;
                commit.files += 1;
            }
        }
    }
    Some(Ok(commits
        .into_iter()
        .map(|c| {
            map(vec![
                ("id", Canon::Str(c.id)),
                ("kind", Canon::Str("commit".to_owned())),
                ("repo", Canon::Str(name.to_owned())),
                ("title", Canon::Str(c.title)),
                ("at", Canon::Str(c.at)),
                ("added", Canon::Int(c.added.into())),
                ("deleted", Canon::Int(c.deleted.into())),
                ("files", Canon::Int(c.files.into())),
            ])
        })
        .collect()))
}

enum GitFailure {
    // evidence.collect catches ValueError and KeyError for this repository.
    Source(String),
    // Other exceptions reach the evidence cursor in watch.cycle.
    Step(&'static str),
}

fn cached_items(
    store: &careerbrew_vault::store::Store<'_>,
    file: &Path,
) -> Option<Result<Vec<Canon>, GitFailure>> {
    use careerbrew_vault::atomic::StoreError;
    let entry = match store.read_json(file, Canon::Null, false) {
        Ok(value) => value,
        // evidence.collect catches JSONDecodeError as a per-repository failure.
        Err(StoreError::Codec("json")) => {
            return Some(Err(GitFailure::Source("invalid JSON".into())))
        }
        Err(_) => return Some(Err(GitFailure::Source("unreadable cache".into()))),
    };
    let bad_type = || Some(Err(GitFailure::Step("TypeError")));
    if !matches!(entry, Canon::Map(_)) {
        return bad_type();
    }
    let items = match get(&entry, "value") {
        Some(Canon::List(items)) => items,
        Some(Canon::Map(pairs)) if pairs.is_empty() => return Some(Ok(Vec::new())),
        Some(Canon::Str(text)) if text.is_empty() => return Some(Ok(Vec::new())),
        None => return Some(Err(GitFailure::Source(key_error("value")))),
        _ => return bad_type(),
    };
    for item in items {
        if !matches!(item, Canon::Map(_)) {
            return bad_type();
        }
        match get(item, "title") {
            Some(Canon::Str(_)) => {}
            None => return Some(Err(GitFailure::Source(key_error("title")))),
            _ => return Some(Err(GitFailure::Step("AttributeError"))),
        }
        if has_float(item) {
            return None;
        }
    }
    Some(Ok(items.clone()))
}

/// The cache file of a source at a commit.
fn cache_file(src: &GitSource, root: &Path, head: &str) -> Option<PathBuf> {
    let key = careerbrew_vault::helpers::digest(&[
        Canon::Str("git-evidence".to_owned()),
        Canon::Str(src.repo.clone()),
        Canon::Str(head.to_owned()),
        src.authors.key(),
    ])
    .ok()?;
    Some(root.join("cache").join(format!("{key}.json")))
}

/// The cache file of a source's `HEAD`, and its items when it is there.
type CacheEntry = (PathBuf, Option<Vec<Canon>>);

/// `rev-parse` and the cache read of one source. Err holds the error text
/// Python records. None refuses.
fn cache_entry(
    src: &GitSource,
    root: &Path,
    store: &careerbrew_vault::store::Store<'_>,
    turn: bool,
) -> Option<Result<CacheEntry, GitFailure>> {
    if src.no_home {
        return Some(Err(GitFailure::Source(
            "Could not determine home directory.".to_owned(),
        )));
    }
    let head = match run_git(&src.repo, &["rev-parse", "HEAD"])? {
        Ok(out) => py_strip(&out).to_owned(),
        Err(text) => return Some(Err(GitFailure::Source(text))),
    };
    let file = cache_file(src, root, &head)?;
    let cached = if file.try_exists().ok()? {
        match cached_items(store, &file)? {
            Ok(rows) => Some(rows),
            Err(error) if turn => return Some(Err(error)),
            Err(_) => return None,
        }
    } else {
        None
    };
    Some(Ok((file, cached)))
}

/// After a turn starts, even an unexpected subprocess or cache error
/// belongs to this repository. There is no second attempt through Python.
fn turn_entry(
    src: &GitSource,
    root: &Path,
    store: &careerbrew_vault::store::Store<'_>,
) -> Result<CacheEntry, GitFailure> {
    cache_entry(src, root, store, true)
        .unwrap_or_else(|| Err(GitFailure::Source("unreadable repository".into())))
}

/// `collect_git` for one source: Ok(rows), or Err(the error text Python
/// records). A missed cache entry is added to `writes`, which the run writes
/// once everything is read; `cache_dir` notes that `paths.sub` made the
/// cache folder. None refuses.
fn collect_git(
    src: &GitSource,
    (file, cached): CacheEntry,
    writes: &mut Vec<(PathBuf, Vec<Canon>)>,
    cache_dir: &mut bool,
) -> Option<Result<Vec<Canon>, String>> {
    *cache_dir = true;
    let items = if let Some((_, items)) = writes.iter().find(|(path, _)| *path == file) {
        items.clone()
    } else if let Some(items) = cached {
        items
    } else {
        let out = match run_git(
            &src.repo,
            &[
                "log",
                "--no-merges",
                "--pretty=format:%H%x1f%aI%x1f%ae%x1f%s",
                "--numstat",
            ],
        )? {
            Ok(out) => out,
            Err(text) => return Some(Err(text)),
        };
        let items = match parse_log(&out, &src.name, &src.authors)? {
            Ok(items) => items,
            Err(text) => return Some(Err(text)),
        };
        writes.push((file, items.clone()));
        items
    };
    let mut rows = Vec::new();
    for item in items {
        let Canon::Map(mut pairs) = item else {
            return None;
        };
        let title = match pairs
            .iter()
            .find(|(k, _)| matches!(k, Canon::Str(name) if name == "title"))
        {
            Some((_, Canon::Str(title))) => title.clone(),
            _ => return None,
        };
        let tags = tags_for(&title).into_iter().map(Canon::Str).collect();
        set(&mut pairs, "tags", Canon::List(tags));
        set(&mut pairs, "origin", Canon::Str(src.origin.clone()));
        rows.push(Canon::Map(pairs));
    }
    Some(Ok(rows))
}

/// True when a value holds a float anywhere (its spelling could differ when
/// the store writes the file back).
fn has_float(value: &Canon) -> bool {
    match value {
        Canon::Float(_) => true,
        Canon::List(items) => items.iter().any(has_float),
        Canon::Map(pairs) => pairs.iter().any(|(k, v)| has_float(k) || has_float(v)),
        _ => false,
    }
}

/// `store.read_jsonl` of a file: every row a map with a string `id`. None
/// when Python could split or read a line another way (a raw line end
/// `json.dumps` never writes), or would raise on a row before any write.
fn jsonl_rows(
    store: &careerbrew_vault::store::Store<'_>,
    path: &Path,
    turn_feed: bool,
) -> Option<Vec<(String, Canon)>> {
    match std::fs::symlink_metadata(path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Some(Vec::new()),
        Ok(meta) if meta.is_file() => {}
        _ => return None,
    }
    let text = store.read_text(path, None, false).ok()??;
    if odd_text(&text) {
        return None;
    }
    let mut rows: Vec<(String, Canon)> = Vec::new();
    for line in text.split('\n') {
        if line.trim().is_empty() {
            continue;
        }
        let row = careerbrew_vault::json_yaml::json_read(line).ok()?;
        if !matches!(row, Canon::Map(_)) {
            return None;
        }
        match get(&row, "id") {
            Some(Canon::Str(id)) => rows.push((id.clone(), row)),
            // An unmarked event needs no evidence key. Leave the feed intact.
            None if turn_feed && !canon_truthy(get(&row, "evidence")) => continue,
            _ => return None,
        }
    }
    Some(rows)
}

/// `feed.evidence_items`: the feed's rows a rule marked evidence that are
/// not personal, as `feed.as_evidence` turns them into evidence. None for a
/// row Python would raise on or store another way.
pub(super) fn feed_evidence(rows: &[(String, Canon)]) -> Option<Vec<Canon>> {
    let mut out = Vec::new();
    for (id, row) in rows {
        if !canon_truthy(get(row, "evidence")) || canon_truthy(get(row, "personal")) {
            continue;
        }
        let (Some(Canon::Str(title)), Some(at @ Canon::Str(_)), Some(Canon::Str(source))) =
            (get(row, "title"), get(row, "at"), get(row, "source"))
        else {
            return None;
        };
        let mut tags: Vec<String> = tags_for(title);
        match get(row, "tags") {
            None | Some(Canon::Null) => {}
            Some(Canon::List(items)) => {
                for item in items {
                    let Canon::Str(tag) = item else {
                        return None;
                    };
                    tags.push(tag.clone());
                }
            }
            Some(_) => return None,
        }
        tags.sort();
        tags.dedup();
        let url = get(row, "url")
            .cloned()
            .unwrap_or(Canon::Str(String::new()));
        let origin = get(row, "origin")
            .cloned()
            .unwrap_or(Canon::Str("user".to_owned()));
        let kind = if source == "pagerduty" {
            "pagerduty"
        } else {
            "feed"
        };
        out.push(map(vec![
            ("id", Canon::Str(id.clone())),
            ("kind", Canon::Str(kind.to_owned())),
            ("title", Canon::Str(title.clone())),
            ("at", at.clone()),
            ("url", url),
            (
                "tags",
                Canon::List(tags.into_iter().map(Canon::Str).collect()),
            ),
            ("origin", origin),
            ("feed_source", Canon::Str(source.clone())),
        ]));
    }
    Some(out)
}

/// The feed rows `memory_sync` reads the way Python does: the fields its
/// `candidates`, `personal_ids` and `targets` read are text, true or false,
/// or a list of text, where the native port reads them the same way.
fn feed_rows_ok(rows: &[(String, Canon)]) -> bool {
    rows.iter().all(|(_, row)| {
        let text = |key| matches!(get(row, key), None | Some(Canon::Null | Canon::Str(_)));
        let flag = |key| matches!(get(row, key), None | Some(Canon::Null | Canon::Bool(_)));
        let texts = |key| match get(row, key) {
            None | Some(Canon::Null) => true,
            Some(Canon::List(items)) => items.iter().all(|i| matches!(i, Canon::Str(_))),
            _ => false,
        };
        flag("personal")
            && ["triage", "title", "source", "url", "channel", "at"]
                .into_iter()
                .all(text)
            && texts("team")
    })
}

/// Each id's last row, as an upsert reads a file.
fn last_by_id<'a>(rows: impl IntoIterator<Item = &'a Canon>) -> BTreeMap<&'a str, &'a Canon> {
    rows.into_iter()
        .filter_map(|row| match get(row, "id") {
            Some(Canon::Str(id)) => Some((id.as_str(), row)),
            _ => None,
        })
        .collect()
}

/// The ids of the personal feed events.
fn personal_ids(feed: &[(String, Canon)]) -> HashSet<&str> {
    feed.iter()
        .filter(|(_, row)| canon_truthy(get(row, "personal")))
        .map(|(id, _)| id.as_str())
        .collect()
}

/// Keeps the moment the read of this row ended.
fn note_end(ends: &mut BTreeMap<String, String>, row: &Canon, at: &str) {
    if let Some(Canon::Str(id)) = get(row, "id") {
        ends.insert(id.clone(), at.to_owned());
    }
}

/// The moment of a source read: the caller's fixed time, else the real one.
pub(super) fn read_stamp() -> String {
    let now = if super::rust16::caller_gave_clock() {
        careerbrew_feed::now_utc()
    } else {
        chrono::Utc::now()
    };
    now.format("%Y-%m-%dT%H:%M:%S+00:00").to_string()
}

/// The row with the moment its source was read.
fn stamped(mut row: Canon, at: &str) -> Canon {
    if let Canon::Map(pairs) = &mut row {
        pairs.push((
            Canon::Str("collected_at".to_owned()),
            Canon::Str(at.to_owned()),
        ));
    }
    row
}

/// When the row's source was read. None: the row does not say.
fn read_at(row: &Canon) -> Option<chrono::DateTime<chrono::FixedOffset>> {
    match get(row, "collected_at") {
        Some(Canon::Str(at)) => careerbrew_vault::clock::aware_at(at),
        _ => None,
    }
}

/// Python's truth value of a stored field.
fn canon_truthy(value: Option<&Canon>) -> bool {
    match value {
        None | Some(Canon::Null) => false,
        Some(Canon::Bool(b)) => *b,
        Some(Canon::Int(n)) => n.to_string() != "0",
        Some(Canon::Float(f)) => *f != 0.0,
        Some(Canon::Str(s) | Canon::Date(s) | Canon::DateTime(s)) => !s.is_empty(),
        Some(Canon::List(items)) => !items.is_empty(),
        Some(Canon::Map(pairs)) => !pairs.is_empty(),
    }
}

/// Python's truth value of a project field.
fn truthy(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(Value::String(s)) => !s.is_empty(),
        Some(Value::Array(items)) => !items.is_empty(),
        Some(Value::Object(map)) => !map.is_empty(),
        Some(Value::Number(n)) => n.as_f64() != Some(0.0),
    }
}

/// `memory_sync._when` of a stored `at`, read with the note writer's own
/// parser (a date alone and a time with no zone count, as in Python): Some(None)
/// when there is no time to read; None for a value that is no text, which
/// Python turns into text another way.
fn when_of(
    root: &Path,
    at: Option<&Canon>,
) -> Option<Option<chrono::DateTime<chrono::FixedOffset>>> {
    match at {
        None | Some(Canon::Null) | Some(Canon::Bool(false)) => Some(None),
        Some(Canon::Str(text)) => Some(
            careerbrew_memory::memory_sync::local_time(root, text)
                .and_then(|when| careerbrew_vault::clock::aware_at(&when)),
        ),
        Some(_) => None,
    }
}

/// One `memory_sync.candidates` item from an evidence row: the fields
/// `targets` reads. None for a value Python would turn into text another way.
fn item_of(row: &Canon) -> Option<Value> {
    let text = |key: &str| -> Option<String> {
        match get(row, key) {
            None | Some(Canon::Null) | Some(Canon::Bool(false)) => Some(String::new()),
            Some(Canon::Str(s)) => Some(s.clone()),
            Some(_) => None,
        }
    };
    Some(serde_json::json!({
        "id": text("id")?,
        "title": text("title")?,
        "url": text("url")?,
        "repo": text("repo")?,
        "channel": text("channel")?,
        "kind": text("kind")?,
    }))
}

/// A notes file path `memory_sync._path` and `_key` read the way the native
/// port does: `~` or `~/...` only, no `.` or `..` part, and (when it exists
/// outside the data folder) a regular UTF-8 file, as Python's
/// `errors="replace"` read and Rust's lossy read agree only on UTF-8.
fn notes_file_ok(root: &Path, memory: &str) -> bool {
    if memory.starts_with('~') && !memory.starts_with("~/") {
        return false;
    }
    let path = Path::new(memory);
    if path.components().any(|c| {
        matches!(
            c,
            std::path::Component::CurDir | std::path::Component::ParentDir
        )
    }) {
        return false;
    }
    let full = if let Some(rest) = memory.strip_prefix("~/") {
        match std::env::var("HOME") {
            Ok(home) => Path::new(&home).join(rest),
            Err(_) => return false,
        }
    } else if path.is_absolute() {
        path.to_path_buf()
    } else {
        root.join(path)
    };
    match std::fs::metadata(&full) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => true,
        Ok(meta) if meta.is_file() => {
            let inside = full
                .canonicalize()
                .ok()
                .zip(root.canonicalize().ok())
                .is_some_and(|(file, root)| file.starts_with(root));
            inside || std::fs::read(&full).is_ok_and(|bytes| String::from_utf8(bytes).is_ok())
        }
        _ => false,
    }
}

/// The sync's saved state must be readable before any write.
fn memory_state_ok(root: &Path) -> Option<()> {
    careerbrew_memory::read_json(root, "work/memory-sync.json", serde_json::json!({}))
        .ok()
        .map(|_| ())
}

fn note_destination_ok(root: &Path, every: &Value, name: &str) -> Option<()> {
    if truthy(every.get(name).and_then(|p| p.get("archived_at"))) {
        return Some(());
    }
    let memory = careerbrew_projects::projects::notes_path(every, name);
    if memory.is_empty()
        || Path::new(&memory)
            .file_name()
            .is_some_and(|n| n == "MEMORY.md")
    {
        return Some(());
    }
    // `sync_out` refuses a `~user` path with its own error, so the sources
    // are still saved (#3023). It imports an unread edit itself.
    if memory.starts_with('~') && !memory.starts_with("~/") {
        return Some(());
    }
    memory_state_ok(root)?;
    notes_file_ok(root, &memory).then_some(())
}

/// The inputs `memory_sync.sync_out` reads when it may write (a terminal and
/// `project_memory_sync` on), checked before any write: the projects, the
/// priority patterns, and every recent work item (`rows`: the stored and
/// found evidence rows, and the feed's rows) that matches a project with a
/// notes file. None when one is a form the native port could read another
/// way.
fn memory_inputs_ok(
    root: &Path,
    settings: &serde_json::Map<String, Value>,
    rows: &[&Canon],
    feed: &[(String, Canon)],
    command_can_run: bool,
) -> Option<()> {
    match settings.get("project_priority") {
        None | Some(Value::Null) => {}
        Some(Value::Array(items)) if items.iter().all(Value::is_string) => {}
        Some(_) => return None,
    }
    let every = careerbrew_projects::projects::load(root).ok()?;
    let projects = match &every {
        Value::Null => return Some(()),
        Value::Object(projects) => projects,
        _ => return None,
    };
    for project in projects.values() {
        let Value::Object(fields) = project else {
            return None;
        };
        for key in ["memory", "parent", "archived_at"] {
            if !matches!(fields.get(key), None | Some(Value::Null | Value::String(_))) {
                return None;
            }
        }
    }
    if projects.is_empty() {
        return Some(());
    }
    if command_can_run {
        // A command can return an item for any project. Check every possible
        // note destination before giving the command a chance to write.
        for name in projects.keys() {
            note_destination_ok(root, &every, name)?;
        }
        careerbrew_projects::project_priority::entries(root).ok()?;
        memory_state_ok(root)?;
        return Some(());
    }
    let feed_items: Vec<&Canon> = feed
        .iter()
        .map(|(_, row)| row)
        .filter(|row| !matches!(get(row, "triage"), Some(Canon::Str(t)) if t == "noise"))
        .collect();
    let mut globs = BTreeMap::new();
    for entry in careerbrew_projects::project_priority::entries(root).ok()? {
        let name = entry.get("name")?.as_str()?.to_owned();
        let patterns = entry
            .get("match")?
            .as_array()?
            .iter()
            .map(|p| p.as_str().map(str::to_owned))
            .collect::<Option<Vec<_>>>()?;
        globs.insert(name, patterns);
    }
    let cut = careerbrew_feed::now() - chrono::Duration::days(NOTE_DAYS);
    for row in rows.iter().copied().chain(feed_items) {
        if canon_truthy(get(row, "personal")) {
            continue;
        }
        let Some(when) = when_of(root, get(row, "at"))? else {
            continue;
        };
        // Python steps back by wall-clock days; near the cut a change of
        // offset could put one item on the other side.
        if (when - cut).num_seconds().abs() < 7200 {
            return None;
        }
        if when < cut {
            continue;
        }
        let item = item_of(row)?;
        for name in careerbrew_memory::memory_sync::targets(&item, &every, &globs) {
            note_destination_ok(root, &every, &name)?;
        }
    }
    Some(())
}

/// The plugin part of `evidence.sources_list()`: each `evidence_sources`
/// file's `sources` then `connectors`, with the plugin's origin. None for a
/// file Python reads another way or raises on.
pub(super) fn plugin_sources(
    store: &careerbrew_vault::store::Store<'_>,
    plugins: &[careerbrew_setup::plugins::Installed],
) -> Option<Vec<(String, Canon)>> {
    let mut out = Vec::new();
    for (origin, path) in
        careerbrew_setup::redaction::plugin_resources(plugins, "evidence_sources")?
    {
        let text = store.read_text(&path, None, false).ok()??;
        if odd_text(&text) {
            return None;
        }
        let data = match store.read_yaml(&path, Canon::Map(Vec::new()), false).ok()? {
            Canon::Null => continue,
            data @ Canon::Map(_) => data,
            _ => return None,
        };
        for key in ["sources", "connectors"] {
            match get(&data, key) {
                None => {}
                Some(Canon::List(items)) => {
                    out.extend(items.iter().map(|item| (origin.clone(), item.clone())));
                }
                Some(_) => return None,
            }
        }
    }
    Some(out)
}

pub(super) fn evidence_sources(
    root: &Path,
    store: &careerbrew_vault::store::Store<'_>,
    plugins: &[careerbrew_setup::plugins::Installed],
) -> Option<Vec<(String, Canon)>> {
    let mut items: Vec<(String, Canon)> = Vec::new();
    for (rel, key) in [
        ("work/sources.yaml", "sources"),
        ("work/connectors.yaml", "connectors"),
    ] {
        match get(&read_yaml(root, rel)?, key) {
            None => {}
            Some(Canon::List(list)) => {
                items.extend(list.iter().map(|item| ("user".to_owned(), item.clone())));
            }
            // `for s in {}` gives Python no source.
            Some(Canon::Map(pairs)) if pairs.is_empty() => {}
            Some(_) => return None,
        }
    }
    items.extend(plugin_sources(store, plugins)?);
    Some(items)
}

/// Validate the row before scheduling it, but record its error only when
/// its turn comes. A preceding repository may fail first.
fn turn_error(row: &Canon) -> Option<&'static str> {
    match get(row, "kind") {
        None if !matches!(row, Canon::Map(_)) => Some("TypeError"),
        None => Some("KeyError"),
        Some(Canon::List(_) | Canon::Map(_)) => Some("TypeError"),
        Some(Canon::Str(kind))
            if kind == "gh" && get(row, "author").is_some_and(|v| !matches!(v, Canon::Str(_))) =>
        {
            Some("TypeError")
        }
        _ => None,
    }
}

/// What the git sources of one watcher turn hold: the commit rows, the number
/// of failed sources, and the cache entries the run saves.
#[derive(Default)]
pub(super) struct GitRead {
    rows: Vec<(PathBuf, Vec<Canon>)>,
    pub(super) interrupted: Option<&'static str>,
    failed: usize,
    /// A connector the turn runs or a `gh` source is configured: the whole
    /// step collects, after every check of the plan.
    pub(super) collects: bool,
    writes: Vec<(PathBuf, Vec<Canon>)>,
    cache_dir: bool,
}

impl GitRead {
    /// Keep source order, including cache hits and repeated repositories.
    pub(super) fn rows_except(&self, failed: &[&Path]) -> Vec<Canon> {
        self.rows
            .iter()
            .filter(|(path, _)| !failed.contains(&path.as_path()))
            .flat_map(|(_, rows)| rows.iter().cloned())
            .collect()
    }
}

/// `evidence.collect`'s sources where each one is a local git repository, a
/// `gh` search or a command or a connector the turn runs. Runs `git` only: no `gh` and no
/// connector request. Writes nothing. None for any other source, or one this cannot read as
/// Python does.
pub(super) fn git_sources(
    root: &Path,
    store: &careerbrew_vault::store::Store<'_>,
    ready: &dyn Fn() -> Option<()>,
) -> Option<GitRead> {
    let plugins = careerbrew_setup::redaction::installed()?;
    let items = evidence_sources(root, store, &plugins)?;
    let mut read = GitRead::default();
    if items.iter().any(|(_, row)| turn_error(row).is_some()) {
        ready()?;
        read.collects = true;
        return Some(read);
    }
    if items.is_empty() {
        return Some(read);
    }
    let base = super::unowned::repo_root()?;
    if !absent(&base.join("knowledge").join("evidence_sources")) || !plain_root(root) {
        return None;
    }
    // Validate the whole mixed list in the collector. Only a Git-only
    // turn can plan its evidence without running plugins or connectors.
    let mut sources = Vec::new();
    for (origin, item) in &items {
        match get(item, "kind") {
            Some(Canon::Str(kind)) if kind == "git" => match git_source(item, origin) {
                Some(source) => sources.push(source),
                None => read.failed += 1,
            },
            Some(Canon::Str(kind)) if kind == "gh" || RUN_KINDS.contains(&kind.as_str()) => {
                read.collects = true;
            }
            _ => {}
        }
    }
    // Mixed turns read each cache at its place in the full collector.
    if read.collects {
        ready()?;
        return Some(read);
    }
    for source in &sources {
        let entry = match turn_entry(source, root, store) {
            Ok(entry) => entry,
            Err(error) => {
                if let GitFailure::Step(class) = error {
                    read.interrupted.get_or_insert(class);
                }
                read.failed += 1;
                continue;
            }
        };
        let cache = entry.0.clone();
        match collect_git(source, entry, &mut read.writes, &mut read.cache_dir) {
            Some(Ok(rows)) => read.rows.push((cache, rows)),
            _ => read.failed += 1,
        }
    }
    Some(read)
}

/// True when a source or a connector is configured.
pub(super) fn any_source(root: &Path, store: &careerbrew_vault::store::Store<'_>) -> Option<bool> {
    let plugins = careerbrew_setup::redaction::installed()?;
    Some(!evidence_sources(root, store, &plugins)?.is_empty())
}

/// The cache entries of a collection, as `store.cached` saves them.
fn save_cache(
    root: &Path,
    store: &careerbrew_vault::store::Store<'_>,
    writes: &[(PathBuf, Vec<Canon>)],
    cache_dir: bool,
) -> Result<(), careerbrew_vault::atomic::StoreError> {
    if cache_dir {
        std::fs::create_dir_all(root.join("cache"))?;
    }
    if !writes.is_empty() {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs_f64();
        for (file, items) in writes {
            let entry = map(vec![
                ("at", Canon::Float(now)),
                ("value", Canon::List(items.clone())),
            ]);
            store.write_json(file, &entry)?;
        }
    }
    Ok(())
}

/// The cache entries and the `work.collect.error` rows of a turn's sources.
pub(super) fn save_git(
    ctx: &Ctx,
    store: &careerbrew_vault::store::Store<'_>,
    read: &GitRead,
) -> (Vec<Canon>, usize) {
    // A read-only cache must not block writes to other repositories or
    // the day plan. The git-only path defers these writes until commit.
    let mut failed = Vec::new();
    for write in &read.writes {
        if save_cache(&ctx.root, store, std::slice::from_ref(write), true).is_err() {
            failed.push(write.0.as_path());
        }
    }
    let failures = read.failed + failed.len();
    if read.cache_dir && read.writes.is_empty() {
        // Cache hits already have a directory. A failed log is counted once.
        let _ = std::fs::create_dir_all(ctx.root.join("cache"));
    }
    for _ in 0..failures {
        emit(
            ctx,
            "work.collect.error",
            &[("source_kind", F::S("git")), ("story", F::S("us-08"))],
        );
    }
    (read.rows_except(&failed), failures)
}

/// The usual `work collect`; None refuses.
pub(super) fn work_collect(ctx: &Ctx) -> Option<Outcome> {
    let mut refreshed = false;
    collect(ctx, &mut refreshed, None, &mut || (), Run::Collect).or_else(|| {
        refreshed.then(|| Outcome {
            stdout: String::new(),
            stderr: "error: collection could not finish after an external operation. Check the connector and collection inputs before retrying.\n".into(),
            code: 2,
            emit_event: false,
        })
    })
}

/// `collect_step`'s checks of saved inputs, with no source read. `checkup`
/// asks before its project refresh sends the first request.
pub(super) fn collect_ready(ctx: &Ctx) -> Option<()> {
    check_sources(ctx, Run::Checks)
}

pub(super) fn turn_ready(ctx: &Ctx) -> Option<()> {
    check_sources(ctx, Run::TurnChecks)
}

fn check_sources(ctx: &Ctx, run: Run<'_>) -> Option<()> {
    let mut counts = None;
    // The checks pin the clock; the refresh after them reads it unpinned.
    super::rust16::keeping_clock(|| {
        collect(ctx, &mut false, Some(&mut counts), &mut || (), run).map(drop)
    })
}

/// `evidence.collect()` as `checkup` runs it: the counts `(new, errors)`,
/// with no memory sync, run page or `cli.run` row. None refuses before any
/// write; Some(None) is a failure after a write or a used sign-in. `sent`
/// says the caller has sent a request: then it never refuses.
pub(super) fn collect_step(
    ctx: &Ctx,
    sent: bool,
    before_writes: &mut dyn FnMut(),
) -> Option<Option<(i64, i64)>> {
    let mut refreshed = sent;
    let mut counts = None;
    let run = if sent { Run::Sent } else { Run::Collect };
    match collect(ctx, &mut refreshed, Some(&mut counts), before_writes, run) {
        Some(_) => Some(counts),
        None => refreshed.then_some(None),
    }
}

/// `collect_step` of a watcher turn, which has written already: a connector
/// that fails in any way is recorded and the step goes on. None is a failed
/// save.
pub(super) fn collect_turn(ctx: &Ctx) -> Option<Option<&'static str>> {
    let failure = std::cell::Cell::new(None);
    let mut counts = None;
    // The turn reads its own clock again after the step.
    super::rust16::keeping_clock(|| {
        let slot = Some(&mut counts);
        collect(ctx, &mut false, slot, &mut || (), Run::Turn(&failure)).map(drop)
    })?;
    counts.map(|_| failure.get())
}

/// How far `collect` goes, and for whom.
#[derive(Clone, Copy, PartialEq)]
enum Run<'a> {
    Checks,
    Collect,
    /// `Collect` after a request: a source that fails is one source error.
    Sent,
    TurnChecks,
    Turn(&'a std::cell::Cell<Option<&'static str>>),
}

fn collect(
    ctx: &Ctx,
    refreshed: &mut bool,
    step: Option<&mut Option<(i64, i64)>>,
    before_writes: &mut dyn FnMut(),
    run: Run<'_>,
) -> Option<Outcome> {
    let started = std::time::Instant::now();
    let root = ctx.root.as_path();
    let context = careerbrew_vault::transfer::Context::from_env().ok()?;
    if context.root.as_path() != root || !plain_root(root) {
        return None;
    }
    let store = context.store();
    // A new home has no key yet: the first sealed write makes it. A lost
    // key beside sealed data still stops before any source runs.
    if store.encryption_enabled()
        && !context.key_file.is_file()
        && (!absent(&context.key_file) || careerbrew_vault::keyfile::has_sealed_data(root))
    {
        return None;
    }
    // `plugins.resources("evidence_sources")` reads the base folder first.
    if !absent(
        &super::unowned::repo_root()?
            .join("knowledge")
            .join("evidence_sources"),
    ) {
        return None;
    }
    let plugins = careerbrew_setup::redaction::installed()?;
    let terms = careerbrew_setup::redaction::sensitive_terms(root, &plugins)?;
    // `evidence.sources_list`: the sources, then the connectors, both
    // "user", then each plugin's evidence files with its origin.
    let items = evidence_sources(root, &store, &plugins)?;
    let skip_judged = matches!(run, Run::TurnChecks | Run::Turn(_))
        && careerbrew_web::watch_input::invalid_rules(&store, root);
    let mut failure = None;
    let mut wanted = Vec::new();
    // The origin of each connector in `wanted`, by its place there.
    let mut origins = std::collections::BTreeMap::new();
    for (origin, item) in &items {
        if matches!(run, Run::TurnChecks | Run::Turn(_)) {
            if matches!(item, Canon::Map(fields) if careerbrew_day::loader::invalid_outlook(fields))
            {
                // The watcher reports this connector once, across all its readers.
                continue;
            }
            if let Some(class) = turn_error(item) {
                wanted.push(Want::Invalid(class));
                continue;
            }
            // Other scalar kinds are hashable but have no registered reader.
            if !matches!(get(item, "kind"), Some(Canon::Str(_))) {
                continue;
            }
        }
        if !matches!(item, Canon::Map(_)) {
            return None;
        }
        let Some(Canon::Str(kind)) = get(item, "kind") else {
            return None;
        };
        match kind.as_str() {
            "gh" | "git" | "command" => {
                let (name, source) = match kind.as_str() {
                    "gh" => ("gh", source(item, origin).map(Want::Gh)),
                    "git" => ("git", git_source(item, origin).map(Want::Git)),
                    _ => (
                        "command",
                        command_source(item, origin, &plugins).map(Want::Command),
                    ),
                };
                wanted.push(match source {
                    Some(source) => source,
                    None if matches!(run, Run::TurnChecks | Run::Turn(_)) => Want::FieldError(name),
                    None => return None,
                });
            }
            // Do not turn unclassified messages into evidence.
            "slack" | "pagerduty" if skip_judged => continue,
            other if super::rust29b_connectors::KINDS.contains(&other) => {
                origins.insert(wanted.len(), origin.clone());
                let checkup = step.is_some() && !matches!(run, Run::Turn(_));
                let settings = super::rust29b_connectors::validate_settings(other, item, checkup)
                    .map(|()| item.clone());
                wanted.push(Want::Connector(other.to_owned(), settings));
            }
            other if RUN_KINDS.contains(&other) => return None,
            _ => {}
        }
    }
    // Slack recognition and PagerDuty evidence pass the work feed's rules,
    // marks and team roster (`feed_judge`). A roster that `team.load` cannot
    // read stays with Python.
    let feed_judged = wanted.iter().any(
        |want| matches!(want, Want::Connector(kind, Ok(_)) if kind == "slack" || kind == "pagerduty"),
    );
    if feed_judged && !team_reads(root) {
        return None;
    }
    // The connector state only when a connector runs: a fixtures folder
    // named in an odd form must not stop a `gh`, `git` or `command` run.
    // The plugin policy's `allowed_connectors`; a configured connector it
    // leaves out fails as one source, with Python's sentence.
    let mut connectors: Option<Vec<String>> = None;
    let mut conn = if wanted
        .iter()
        .any(|want| matches!(want, Want::Connector(..)))
    {
        let policy = careerbrew_setup::plugins::effective_policy().ok()?;
        match policy.get("allowed_connectors")? {
            Value::Null => {}
            Value::Array(entries) => {
                connectors = Some(
                    entries
                        .iter()
                        .map(|entry| entry.as_str().map(str::to_owned))
                        .collect::<Option<_>>()?,
                );
            }
            _ => return None,
        }
        if wanted.iter().any(|want| {
            matches!(want, Want::Connector(kind, Ok(cfg)) if super::rust29b_connectors::needs_python(kind, cfg))
        }) {
            return None;
        }
        // Asked before the caller's first request: this run would refuse
        // such an address.
        if matches!(run, Run::Checks | Run::TurnChecks)
            && wanted.iter().any(|want| {
                matches!(want, Want::Connector(kind, Ok(cfg)) if super::rust29b_connectors::odd_address(kind, cfg))
            })
        {
            return None;
        }
        Some(super::rust29b_connectors::Conn::new(&ctx.root)?)
    } else {
        None
    };
    if let Some(conn) = conn.as_mut() {
        conn.turn = matches!(run, Run::Turn(_));
        conn.terms = ctx.scan_terms()?.0;
    }
    let mut source_events: Vec<Ev> = Vec::new();
    let clock_was_pinned = careerbrew_vault::clock::text().is_some();
    let settings = pin_clock(root)?;
    let settings = match &settings {
        Value::Null => serde_json::Map::new(),
        Value::Object(map) => map.clone(),
        _ => return None,
    };
    let flag = |key: &str| match settings.get(key) {
        None => Some(true),
        Some(Value::Bool(b)) => Some(*b),
        Some(_) => None,
    };
    // Check the current summaries before any source runs. A source can add
    // a report, so take the final list and identity at the time of writing.
    let report_folder = if step.is_none() && flag("run_pages")? {
        let folder = root.join("out/reports");
        if summaries_with_seq(&folder, saved_report_seq)?
            .iter()
            .any(|summary| summary.seq == i64::MAX)
        {
            return None;
        }
        Some(folder)
    } else {
        None
    };
    let memory_sync = step.is_none() && flag("project_memory_sync")?;
    // `may_show_business`: a terminal or a plugin policy that lets agents
    // read business text (no web request here).
    let allowed = ctx.terminal() || careerbrew_setup::redaction::agent_may_read_business(&plugins)?;

    let path = root.join("work").join("evidence.jsonl");
    let have = jsonl_rows(&store, &path, false)?;
    let feed_path = root.join("work/feed/events.jsonl");
    let turn_feed = matches!(run, Run::TurnChecks | Run::Turn(_));
    // Each row keeps the moment its source read began (#3297). When two
    // collects overlap, the stored row stays only when its source was read
    // after this collect's read of that source had ended.
    // `pin_clock` froze the command's clock at its start, so without a time
    // from the caller each read takes the real one.
    let stamp = read_stamp;
    let feed_read_at = stamp();
    let feed = jsonl_rows(&store, &feed_path, turn_feed)?;
    let feed_read_to = stamp();
    if !feed_rows_ok(&feed) {
        return None;
    }
    if feed_judged {
        if let Some(conn) = conn.as_mut() {
            conn.judge = feed_judge(root, &feed)?;
        }
    }
    // Python reads `personal` as truth, the note writer as `true` alone. A
    // stored row they read two ways hands over before any source runs; a
    // new row with such a value never becomes evidence.
    let two_ways = |row: &Canon| {
        let personal = get(row, "personal");
        canon_truthy(personal) && !matches!(personal, Some(Canon::Bool(true)))
    };
    // `sync_out` builds its plan only when business text may show.
    if memory_sync && allowed && have.iter().any(|(_, row)| two_ways(row)) {
        return None;
    }
    // Read before any source runs, so a damaged feed row hands over whole.
    let from_feed = feed_evidence(&feed)?;
    if matches!(run, Run::Checks | Run::TurnChecks) {
        return Some(Outcome {
            stdout: String::new(),
            stderr: String::new(),
            code: 0,
            emit_event: false,
        });
    }
    let command_can_run = wanted
        .iter()
        .any(|want| matches!(want, Want::Command(source) if source.argv.is_some()));
    if memory_sync && allowed && command_can_run {
        memory_inputs_ok(root, &settings, &[], &[], true)?;
    }
    let mut found: Vec<Canon> = Vec::new();
    let mut reasons: Vec<String> = Vec::new();
    let mut cache_writes: Vec<(PathBuf, Vec<Canon>)> = Vec::new();
    let mut cache_dir = false;
    // A turn has passed preflight. Commands must see the same earlier
    // calls and cache writes as the other sources. Standalone collection
    // defers commands until every possible handover has been checked.
    let mut order: Vec<usize> = (0..wanted.len()).collect();
    if !matches!(run, Run::Turn(_)) {
        order.sort_by_key(|&n| matches!(wanted[n], Want::Command(_)));
    }
    let mut ran = Vec::new();
    // `refreshed` also counts a GitHub read; `acted` is a command or connector.
    let mut acted = *refreshed;
    // These runs have written or sent: a failed source never hands over.
    let records = matches!(run, Run::Turn(_) | Run::Sent);
    // Unlike Python, a turn records a missing kind or non-iterable cache
    // value on the evidence cursor and still runs the later sources.
    for n in order {
        let mut events = Vec::new();
        let read_from = stamp();
        let (kind, result) = match &wanted[n] {
            Want::FieldError(kind) => (*kind, Err("invalid source field".to_owned())),
            Want::Invalid(class) => {
                failure.get_or_insert(*class);
                continue;
            }
            Want::Gh(src) => (
                "gh",
                match collect_gh(src, records, &terms) {
                    Some(result) => {
                        // GitHub has answered: a later stop must not hand
                        // over, or Python asks it again (#1770).
                        *refreshed = true;
                        result
                    }
                    None if records => Err("unreadable answer".to_owned()),
                    None => return None,
                },
            ),
            Want::Git(src) => {
                let entry = if records {
                    turn_entry(src, root, &store)
                } else {
                    cache_entry(src, root, &store, false)?
                };
                let result = match entry {
                    Ok(entry) => {
                        let rows = collect_git(src, entry, &mut cache_writes, &mut cache_dir);
                        match rows {
                            None if records => Err("unreadable git log".into()),
                            None => return None,
                            Some(rows) if matches!(run, Run::Turn(_)) => {
                                let saved = save_cache(root, &store, &cache_writes, cache_dir);
                                cache_writes.clear();
                                cache_dir = false;
                                saved
                                    .map_err(|_| "cannot save git cache".to_owned())
                                    .and(rows)
                            }
                            Some(rows) => rows,
                        }
                    }
                    Err(GitFailure::Source(text)) => Err(text),
                    Err(GitFailure::Step(class)) => {
                        failure.get_or_insert(class);
                        Err(class.to_owned())
                    }
                };
                // `work collect` shows Python's own decode error text, which
                // this does not spell. A watcher turn has written by now and
                // only counts the error, as Python does.
                if !records && matches!(&result, Err(text) if text == NOT_UTF8) {
                    return None;
                }
                ("git", result)
            }
            Want::Command(src) => {
                let result = collect_command(src, &mut acted);
                *refreshed |= acted;
                ("command", result)
            }
            Want::Connector(kind, settings) => {
                match (refusal(kind, connectors.as_deref()), settings) {
                    (Some(text), _) => (kind.as_str(), Err(text)),
                    (None, Err(reason)) => (kind.as_str(), Err(reason.clone())),
                    (None, Ok(cfg)) => {
                        let conn = conn.as_mut()?;
                        conn.origin = origins.get(&n)?.clone();
                        let result = conn.run(cfg, kind, &mut acted);
                        *refreshed |= acted;
                        events.append(&mut conn.events);
                        (
                            kind.as_str(),
                            match result {
                                Ok(rows) => Ok(rows),
                                Err(fail) => Err(match fail.text() {
                                    Some(text) => text,
                                    // Only the count and the event are kept.
                                    None if records => "unreadable answer".to_owned(),
                                    None => return None,
                                }),
                            },
                        )
                    }
                }
            }
        };
        let read_to = stamp();
        ran.push((n, kind, result, events, read_from, read_to));
    }
    ran.sort_by_key(|(n, ..)| *n);
    let read_end = ran
        .iter()
        .map(|(.., read_to)| read_to)
        .chain([&feed_read_to])
        .max()
        .and_then(|at| careerbrew_vault::clock::aware_at(at))
        .map_or(0, |at| at.timestamp());
    // `work collect` counts what each source returned (#101). A turn does not.
    let mut counts = step.is_none().then(SourceCounts::default);
    // When the read of each row ended. A later copy of an id replaces an
    // earlier one, as in the store.
    let mut ends: BTreeMap<String, String> = BTreeMap::new();
    for (_, kind, result, mut events, read_from, read_to) in ran {
        let complete = !events.iter().any(|event| matches!(event, Ev::Cut(_)));
        if !complete {
            reasons.push(format!(
                "{kind}: incomplete list (fix: careerbrew work collect)"
            ));
            events.retain(|event| !matches!(event, Ev::Run(..)));
            source_events.push(Ev::CollectError(kind.to_owned()));
        }
        if let Some(counts) = counts.as_mut() {
            counts.add(kind, result.as_deref().ok(), complete);
        }
        source_events.append(&mut events);
        match result {
            // Personal events never become evidence (issue #72).
            Ok(rows) => found.extend(
                rows.into_iter()
                    .filter(|row| !canon_truthy(get(row, "personal")))
                    .inspect(|row| note_end(&mut ends, row, &read_to))
                    .map(|row| stamped(row, &read_from)),
            ),
            Err(text) => {
                let text: String = careerbrew_policy::outputs::redact(&text, &terms)
                    .chars()
                    .take(200)
                    .collect();
                reasons.push(format!("{kind}: {text}"));
                source_events.push(Ev::CollectError(kind.to_owned()));
            }
        }
    }
    if let Some(counts) = counts.as_mut() {
        counts.add_feed(&from_feed);
    }
    found.extend(
        from_feed
            .into_iter()
            .inspect(|row| note_end(&mut ends, row, &feed_read_to))
            .map(|row| stamped(row, &feed_read_at)),
    );
    if memory_sync && allowed && !command_can_run {
        let rows: Vec<&Canon> = have
            .iter()
            .map(|(_, row)| row)
            .chain(found.iter())
            .collect();
        if memory_inputs_ok(root, &settings, &rows, &feed, false).is_none() {
            // Nothing is written yet. After a GitHub read alone Python still
            // takes the run, because it imports an unread note edit (#1770).
            *refreshed = acted;
            return None;
        }
    }

    let errors = reasons.len() as i64;
    // No refusal after this point. Keep the OS reason without a path.
    before_writes();
    let save_error = |step: &str, error: Option<std::io::Error>| {
        emit(
            ctx,
            "cli.error",
            &[
                ("command", F::S("work.collect")),
                ("error", F::S("oserror")),
                ("via", F::S(ctx.env.caps.via)),
            ],
        );
        let detail = error.map(|e| format!(": {e}")).unwrap_or_default();
        Outcome {
            stdout: String::new(),
            stderr: say(&format!("error: could not save {step}{detail}"), &terms),
            code: 1,
            emit_event: false,
        }
    };
    let store_failure = |step: &str, error| match error {
        careerbrew_vault::atomic::StoreError::Io(e) => save_error(step, Some(e)),
        _ => save_error(step, None),
    };
    if let Err(error) = save_cache(root, &store, &cache_writes, cache_dir) {
        return Some(store_failure("the source cache", error));
    }
    // The source events, in the order Python writes them.
    for event in &source_events {
        match event {
            Ev::Missing(kind) => emit(ctx, "secret.missing", &[("source_kind", F::S(kind))]),
            Ev::Run(kind, items) => emit(
                ctx,
                "connector.run",
                &[
                    ("items", F::I(*items)),
                    ("source_kind", F::S(kind)),
                    ("status", F::S("ok")),
                ],
            ),
            Ev::CollectError(kind) => emit(
                ctx,
                "work.collect.error",
                &[("source_kind", F::S(kind)), ("story", F::S("us-08"))],
            ),
            Ev::Cut(_) => {}
        }
    }
    if let (Run::Turn(slot), Some(class)) = (run, failure) {
        slot.set(Some(class));
        *step? = Some((0, errors));
        return Some(Outcome {
            stdout: String::new(),
            stderr: String::new(),
            code: 0,
            emit_event: false,
        });
    }
    // Read the feed again under the evidence lock: the owner can mark an
    // event personal while the sources run (#3297).
    // A row another command removed since this run read the file stays
    // removed. A row it changed stays unless this run read its source no
    // earlier (#3297).
    let mut left = 0;
    // Another command can save during the run, so the totals come from the
    // same read as the write (#3297).
    let mut existing = 0;
    let mut seen = HashSet::new();
    let mut marked = HashSet::new();
    let save = store.upsert_jsonl_with(&path, VERSION_FIELDS, |stored| {
        let now = jsonl_rows(&store, &feed_path, turn_feed)
            .ok_or(careerbrew_vault::atomic::StoreError::Codec("feed"))?;
        // Only the events that became personal during this run.
        let mut gone = HashSet::new();
        for id in personal_ids(&now).difference(&personal_ids(&feed)) {
            gone.extend(careerbrew_memory::memory_sync::aliases(id));
            gone.insert((*id).to_owned());
        }
        found.retain(|row| !matches!(get(row, "id"), Some(Canon::Str(id)) if gone.contains(id)));
        // The store keeps the last copy of one id, so this run's rows are
        // joined before one is compared with the stored row (#3297).
        let mut found: Vec<Canon> = careerbrew_vault::store::index_rows(
            found,
            |row| match get(row, "id") {
                Some(Canon::Str(id)) => Ok(id.clone()),
                _ => Err(careerbrew_vault::atomic::StoreError::Codec("jsonl-id")),
            },
            |_| {},
        )?
        .into_values()
        .collect();
        let before = last_by_id(have.iter().map(|(_, row)| row));
        let after = last_by_id(stored);
        existing = after.len() as i64;
        seen = before
            .keys()
            .chain(after.keys())
            .map(|id| (*id).to_owned())
            .collect();
        found.retain(|row| {
            let Some(Canon::Str(id)) = get(row, "id") else {
                return true;
            };
            let theirs = after.get(id.as_str());
            if before.get(id.as_str()) == theirs {
                return true;
            }
            let Some(theirs) = theirs else {
                left += 1;
                return false;
            };
            if VERSION_FIELDS
                .iter()
                .all(|field| get(theirs, field) == get(row, field))
            {
                return false;
            }
            let ours_end = ends
                .get(id.as_str())
                .and_then(|at| careerbrew_vault::clock::aware_at(at));
            let newer = matches!(
                (read_at(theirs), ours_end),
                (Some(theirs), Some(end)) if theirs <= end
            );
            left += usize::from(!newer);
            newer
        });
        marked = gone;
        Ok(found)
    });
    let new = match save {
        // At most one addition for each row, bounded above before writing.
        Ok((added, _)) => added as i64,
        // The feed is read again under the lock, so name it, not the save.
        Err(careerbrew_vault::atomic::StoreError::Codec("feed")) => {
            let mut failed = save_error("work evidence", None);
            failed.stderr = say(
                "error: could not read the work feed (work/feed/events.jsonl), so no work evidence was saved. Check that file and collect again",
                &terms,
            );
            return Some(failed);
        }
        Err(error) => return Some(store_failure("work evidence", error)),
    };
    let total = existing + new;
    emit(
        ctx,
        "work.collect",
        &[
            ("errors", F::I(errors)),
            ("new", F::I(new)),
            ("status", F::S("ok")),
        ],
    );
    // The totals of this collect, for the warning of the next one.
    let counts_path = root.join("work").join("collect-counts.json");
    let mut fewer = Vec::new();
    let sources = counts
        .map(|counts| counts.against(seen, &marked))
        .unwrap_or_default();
    // One lock over the read and the write: a failed source writes back the
    // total it read, and another collect must not save in between (#3297).
    let save_counts = || {
        // Unreadable totals only lose one warning, so they never stop a run.
        let last: BTreeMap<String, i64> = store
            .read_text(&counts_path, None, false)
            .ok()
            .flatten()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default();
        // A collect whose reads ended after ours saved first, so its totals
        // are the newer ones (#3309). A gap of over a day is a moved clock.
        let theirs = last.get(TOTALS_READ).copied();
        if theirs.is_some_and(|at| (read_end + 1..=read_end + 86_400).contains(&at)) {
            return Ok(());
        }
        let mut next = BTreeMap::new();
        for source in &sources {
            let was = last.get(&source.id).copied();
            if let (Some((_, total)), Some(was)) = (source.count, was) {
                if total < was {
                    fewer.push(format!("{} ({total}, was {was})", source.id));
                }
            }
            // A failed source keeps the total of its last good collect.
            if let Some(total) = source.count.map(|(_, total)| total).or(was) {
                next.insert(source.id.clone(), total);
            }
        }
        let counted = sources.iter().any(|source| source.count.is_some());
        if let Some(at) = counted.then_some(read_end).or(theirs) {
            next.insert(TOTALS_READ.to_owned(), at);
        }
        serde_json::to_string(&next)
            .map_err(|_| careerbrew_vault::atomic::StoreError::Codec("json"))
            .and_then(|text| store.write_text(&counts_path, &text))
    };
    if !sources.is_empty() {
        let saved = careerbrew_vault::lock::with_lock(&counts_path, save_counts)
            .map_err(Into::into)
            .and_then(|saved| saved);
        if let Err(error) = saved {
            return Some(store_failure("the source counts", error));
        }
    }
    if let Some(slot) = step {
        *slot = Some((new, errors));
        return Some(Outcome {
            stdout: String::new(),
            stderr: String::new(),
            code: 0,
            emit_event: false,
        });
    }
    let Ok(memory) = careerbrew_memory::memory_sync::sync_out(root, allowed) else {
        return Some(save_error("project memory", None));
    };
    let refused: Vec<&str> = memory
        .get("refused")
        .and_then(Value::as_array)
        .map(|names| names.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    let count = |key: &str| memory.get(key).and_then(Value::as_i64).unwrap_or(0);
    let (notes, projects, removed, failed) = (
        count("notes"),
        count("projects"),
        count("removed"),
        count("errors"),
    );
    if removed > 0 {
        emit(
            ctx,
            "work.memory.forget",
            &[("dropped", F::I(removed)), ("status", F::S("ok"))],
        );
    }
    if notes > 0 || failed > 0 {
        emit(
            ctx,
            "work.memory.out",
            &[
                ("errors", F::I(failed)),
                ("notes", F::I(notes)),
                ("projects", F::I(projects)),
                ("status", F::S(if failed > 0 { "error" } else { "ok" })),
            ],
        );
    }
    let line = format!("evidence: {new} new, {total} total, {errors} source error(s)");
    let texts: Vec<String> = reasons.clone();
    let memory_parts = memory_parts(notes, projects, removed);
    let mut stdout = if let Some(folder) = report_folder {
        let mut page = page(new, total, &texts, &memory_parts, notes, removed);
        page.sources = sources.clone();
        match finish(ctx, &page, &terms, &folder, clock_was_pinned) {
            Ok(text) => text,
            Err(error) => return Some(save_error("the run page", Some(error))),
        }
    } else {
        let mut out = say(&line, &terms);
        for reason in &texts {
            out.push_str(&say(&format!("  source error {reason}"), &terms));
        }
        for part in &memory_parts {
            out.push_str(&say(&format!("project memory: {part}"), &terms));
        }
        out
    };
    // The run page text ends with its status line, which stays the last line.
    let status = if stdout.starts_with("page: ") {
        let body = stdout.trim_end_matches('\n');
        stdout.split_off(body.rfind('\n').map_or(0, |at| at + 1))
    } else {
        String::new()
    };
    for source in &sources {
        let line = match source.count {
            Some((new, total)) => format!("source {}: {new} new, {total} total", source.id),
            None => format!("source {}: failed", source.id),
        };
        stdout.push_str(&say(&line, &terms));
    }
    for event in &source_events {
        if let Ev::Cut(said) = event {
            stdout.push_str(&say(&format!("note: {said}"), &terms));
        }
    }
    if left > 0 {
        let line = format!(
            "note: {left} evidence row(s) changed while this collect read its sources, so they stay as they are; to read the sources again, run: careerbrew work collect"
        );
        stdout.push_str(&say(&line, &terms));
    }
    if !fewer.is_empty() {
        let line = format!(
            "warning: fewer items than at the last collect: {}",
            fewer.join(", ")
        );
        stdout.push_str(&say(&line, &terms));
    }
    for name in &refused {
        let line = format!(
            "error: project {name}: the notes path starts with ~user, which careerbrew cannot read (fix: careerbrew work project memory {name} /full/path)"
        );
        stdout.push_str(&say(&line, &terms));
    }
    stdout.push_str(&status);
    let code = i32::from(errors > 0 || !refused.is_empty());
    // `cli.main` adds `saves` for this command (time_saved.COMMAND_ACTION).
    let ms = i64::try_from(started.elapsed().as_millis()).unwrap_or(0);
    crate::events::ran();
    emit(
        ctx,
        "cli.run",
        &[
            ("command", F::S("work.collect")),
            ("ms", F::I(ms)),
            ("saves", F::S("evidence")),
            ("status", F::S(if code == 0 { "ok" } else { "fail" })),
            ("via", F::S(ctx.env.caps.via)),
        ],
    );
    Some(Outcome {
        stdout,
        stderr: String::new(),
        code,
        emit_event: false,
    })
}

/// What one source returned in one collect. No content and no names.
#[derive(Clone)]
struct SourceCount {
    /// The kind, with `#2`, `#3` for a repeated kind, in configured order.
    id: String,
    /// New ids and all ids. None: the source failed.
    count: Option<(i64, i64)>,
}

/// The ids each source gave, counted once the stored ids are known.
#[derive(Default)]
struct SourceCounts {
    /// The source's name, its ids and whether its list is complete.
    /// No ids: the source failed.
    sources: Vec<(String, Option<HashSet<String>>, bool)>,
}

impl SourceCounts {
    /// Personal events never become evidence, so they are not counted.
    fn add(&mut self, kind: &str, rows: Option<&[Canon]>, complete: bool) {
        let repeats = self
            .sources
            .iter()
            .filter(|(id, ..)| id.split('#').next() == Some(kind))
            .count();
        let id = match repeats {
            0 => kind.to_owned(),
            n => format!("{kind}#{}", n + 1),
        };
        let ids = rows.map(|rows| {
            rows.iter()
                .filter(|row| !canon_truthy(get(row, "personal")))
                .filter_map(|row| match get(row, "id") {
                    Some(Canon::Str(id)) => Some(id.clone()),
                    _ => None,
                })
                .collect()
        });
        self.sources.push((id, ids, complete));
    }

    /// The work feed is a source only when it gives rows.
    fn add_feed(&mut self, rows: &[Canon]) {
        if !rows.is_empty() {
            self.add("feed", Some(rows), true);
        }
    }

    /// `seen` holds the stored ids. An id is new for its first source only.
    /// `marked` ids became personal during the run, so they count nowhere.
    fn against(self, mut seen: HashSet<String>, marked: &HashSet<String>) -> Vec<SourceCount> {
        let mut out = Vec::new();
        for (id, mut ids, complete) in self.sources {
            if let Some(ids) = ids.as_mut() {
                ids.retain(|id| !marked.contains(id));
                if id == "feed" && ids.is_empty() {
                    continue;
                }
            }
            let count = ids.map(|ids| {
                let total = ids.len() as i64;
                let new = ids.into_iter().filter(|id| seen.insert(id.clone())).count();
                (new as i64, total)
            });
            // An incomplete list still claims its ids, but shows no count.
            let count = count.filter(|_| complete);
            out.push(SourceCount { id, count });
        }
        out
    }
}

/// The project memory lines `_memory_notes` prints and `runs.work_collect`
/// joins into its "Updated project memory files" item.
fn memory_parts(notes: i64, projects: i64, removed: i64) -> Vec<String> {
    let mut parts = Vec::new();
    if notes > 0 {
        parts.push(format!("{notes} note(s) written to {projects} project(s)"));
    }
    if removed > 0 {
        parts.push(format!("{removed} note(s) of events now personal removed"));
    }
    parts
}

#[derive(Default)]
struct Item {
    label: String,
    id: String,
    evidence: String,
    why: String,
    command: String,
}

struct Page {
    done: Vec<Item>,
    blockers: Vec<Item>,
    next: Vec<Item>,
    counts: [(&'static str, i64); 5],
    headline: String,
    /// Only the JSON summary holds these counts (#101).
    sources: Vec<SourceCount>,
}

impl Page {
    fn status(&self) -> &'static str {
        if self.blockers.is_empty() {
            "ok"
        } else {
            "blocked"
        }
    }
}

/// `runs.command_in`: the first backticked text, else the text after
/// `fix:` (an optional `run `) up to a parenthesis, else "".
pub(super) fn command_in(text: &str) -> String {
    // `` `([^`]+)` ``: the first pair of backticks with text between them.
    let mut from = 0;
    while let Some(start) = text[from..].find('`').map(|i| from + i) {
        let rest = &text[start + 1..];
        match rest.find('`') {
            Some(0) => from = start + 1,
            Some(end) => return py_strip(&rest[..end]).to_owned(),
            None => break,
        }
    }
    // `fix:\s*(?:run\s+)?([^()]+)`: the first `fix:` with text after it.
    let mut from = 0;
    while let Some(at) = text[from..].find("fix:").map(|i| from + i) {
        if let Some(found) = fix_capture(&text[at + 4..]) {
            return py_strip(found).trim_end_matches('.').to_owned();
        }
        from = at + 1;
    }
    String::new()
}

/// The `([^()]+)` group after `fix:`, with the regex's backtracking: the
/// longest text with no parenthesis after the spaces and an optional `run `.
fn fix_capture(after: &str) -> Option<&str> {
    let rest = after.trim_start_matches(py_space);
    let group = |text: &str| -> Option<usize> {
        let end = text.find(['(', ')']).unwrap_or(text.len());
        (end > 0).then_some(end)
    };
    if let Some(tail) = rest.strip_prefix("run") {
        let spaces = tail.len() - tail.trim_start_matches(py_space).len();
        if spaces > 0 {
            let body = &tail[spaces..];
            if let Some(end) = group(body) {
                return Some(&body[..end]);
            }
            // `\s+` gives its last space back to the group first.
            if spaces > 1 {
                let last = tail[..spaces].char_indices().last()?.0;
                return Some(&tail[last..spaces]);
            }
        }
    }
    // Without `run `, the spaces `\s*` took may be given back to the group
    // only when nothing else matches, and then they are stripped anyway.
    if let Some(end) = group(rest) {
        return Some(&rest[..end]);
    }
    let end = group(after)?;
    Some(&after[..end])
}

/// Python `connectors.run` for a connector the plugin policy leaves out:
/// `ConnectorError`, with the allowed list in Python's list form.
pub(super) fn refusal(kind: &str, allowed: Option<&[String]>) -> Option<String> {
    let allowed = allowed?;
    if allowed.iter().any(|entry| entry == kind) {
        return None;
    }
    let names: Vec<String> = allowed
        .iter()
        .map(|entry| careerbrew_policy::approvals::py_repr(entry))
        .collect();
    Some(format!(
        "connector {kind} is not allowed by plugin policy (allowed: [{}])",
        names.join(", ")
    ))
}

/// The judge of Slack and PagerDuty rows. Some(None) with no rules file and
/// no marked event: then the built-in rules change nothing. None hands over a
/// rules file or a roster this cannot read.
fn feed_judge(
    root: &Path,
    feed: &[(String, Canon)],
) -> Option<Option<super::rust29b_connectors::Judge>> {
    // `feed._marks()`; a stored null is no mark.
    let marks: std::collections::BTreeMap<String, bool> = feed
        .iter()
        .filter_map(|(id, row)| match get(row, "marked") {
            None | Some(Canon::Null) => None,
            marked => Some((id.clone(), canon_truthy(marked))),
        })
        .collect();
    let owned = !absent(&root.join("work/feed-rules.yaml"));
    if !owned && marks.is_empty() {
        return Some(None);
    }
    let rules = match careerbrew_feed::feed::rules(root) {
        Ok(rules) => Ok(rules),
        Err(error) if error.class == "FeedError" => Err(error.message),
        Err(_) => return None,
    };
    // Only an owner rule can match on the roster.
    let roster = if owned {
        careerbrew_feed::feed::roster(root).ok()?
    } else {
        Vec::new()
    };
    Some(Some(super::rust29b_connectors::Judge {
        rules,
        marks,
        roster,
    }))
}

/// True when `work/team.yaml` is absent, or `team.load` reads it with no
/// error: a mapping (or an empty file) whose `team` is missing, null or a
/// list. Any other form refuses, so Python raises as it does.
fn team_reads(root: &Path) -> bool {
    if absent(&root.join("work/team.yaml")) {
        return true;
    }
    read_yaml(root, "work/team.yaml").is_some_and(|data| {
        matches!(
            get(&data, "team"),
            None | Some(Canon::Null | Canon::List(_))
        )
    })
}

/// `str.strip()`.
pub(super) fn py_strip(text: &str) -> &str {
    text.trim_matches(py_space)
}

/// `runs.work_collect`.
fn page(
    new: i64,
    total: i64,
    reasons: &[String],
    memory_parts: &[String],
    notes: i64,
    removed: i64,
) -> Page {
    let errors = i64::try_from(reasons.len()).unwrap_or(0);
    let evidence = format!("{new} new, {total} total, {errors} source error(s)");
    let headline = format!("evidence: {evidence}");
    let mut done = vec![Item {
        label: "Collected work evidence".into(),
        id: "collect".into(),
        evidence,
        command: COMMAND.into(),
        ..Item::default()
    }];
    if !memory_parts.is_empty() {
        done.push(Item {
            label: "Updated project memory files".into(),
            id: "memory".into(),
            evidence: memory_parts.join("; "),
            ..Item::default()
        });
    }
    let mut blockers = Vec::new();
    for (n, reason) in reasons.iter().enumerate() {
        let (kind, why) = match reason.split_once(": ") {
            Some((kind, why)) => (kind, why),
            None => (reason.as_str(), ""),
        };
        let command = match command_in(why) {
            found if found.is_empty() => "careerbrew connectors list".to_owned(),
            found => found,
        };
        blockers.push(Item {
            label: format!("Source {kind} failed"),
            id: format!("source-{}", n + 1),
            why: if why.is_empty() {
                reason.clone()
            } else {
                why.to_owned()
            },
            command,
            ..Item::default()
        });
    }
    let mut next = Vec::new();
    if !blockers.is_empty() {
        next.push(Item {
            label: "Fix the failing source(s), then collect again".into(),
            id: "again".into(),
            command: COMMAND.into(),
            ..Item::default()
        });
    }
    if new > 0 {
        next.push(Item {
            label: format!("Update the promotion case with {new} new item(s)"),
            id: "promo".into(),
            command: "careerbrew work promo".into(),
            ..Item::default()
        });
    }
    next.push(Item {
        label: "See what is still missing, by priority".into(),
        id: "gaps".into(),
        command: "careerbrew work gaps".into(),
        ..Item::default()
    });
    Page {
        done,
        blockers,
        next,
        counts: [
            ("new", new),
            ("total", total),
            ("source_errors", errors),
            ("memory_notes", notes),
            ("memory_removed", removed),
        ],
        headline,
        sources: Vec::new(),
    }
}

/// Read the current report list after collection and keep a late error native.
fn finish(
    ctx: &Ctx,
    page: &Page,
    terms: &[String],
    folder: &Path,
    clock_was_pinned: bool,
) -> std::io::Result<String> {
    // The list is read, written and pruned under one lock: two collects at
    // the same moment give two numbers and keep the page limit (#1770).
    let _lock = careerbrew_vault::lock::acquire_parent(&folder.join("latest.json"))?;
    let kept = summaries_with_seq(folder, saved_report_seq)
        .ok_or_else(|| std::io::Error::other("could not read the current report summaries"))?;
    let seq = kept
        .iter()
        .map(|summary| summary.seq)
        .max()
        .unwrap_or(0)
        .max(0)
        .checked_add(1)
        .ok_or_else(|| std::io::Error::other("report sequence is out of range"))?;
    let stamp = if clock_was_pinned {
        careerbrew_feed::now_iso()
    } else {
        chrono::Utc::now()
            .with_timezone(&careerbrew_feed::local_zone())
            .to_rfc3339_opts(chrono::SecondsFormat::Secs, false)
    };
    let id = new_id(&kept, folder, &stamp, seq)
        .ok_or_else(|| std::io::Error::other("could not format the report time"))?;
    let path = folder.join(format!("{id}.html"));
    let html = render(page, &id);
    let data = summary_json(page, &stamp, &id, &path.display().to_string(), seq, terms);
    std::fs::write(&path, &html)?;
    std::fs::write(folder.join(format!("{id}.json")), &data)?;
    std::fs::write(folder.join("latest.html"), &html)?;
    std::fs::write(folder.join("latest.json"), &data)?;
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
    let count = |n: usize| i64::try_from(n).unwrap_or(0);
    emit(
        ctx,
        "report.write",
        &[
            ("blockers", F::I(count(page.blockers.len()))),
            ("command", F::S(RUN)),
            ("done", F::I(count(page.done.len()))),
            ("next", F::I(count(page.next.len()))),
            ("status", F::S(page.status())),
        ],
    );
    let first = page
        .next
        .first()
        .filter(|n| !n.command.is_empty())
        .map(|n| format!("; next: {}", n.command))
        .unwrap_or_default();
    let mut out = say(&format!("page: {}", path.display()), terms);
    out.push_str(&say(
        &format!(
            "{RUN}: {}: {}; {} done, {} blocker(s), {} next action(s){first} (agents: careerbrew report latest --json)",
            page.status(),
            page.headline,
            page.done.len(),
            page.blockers.len(),
            page.next.len()
        ),
        terms,
    ));
    Ok(out)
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

/// `report.render` of a run with no table or log.
fn render(page: &Page, id: &str) -> String {
    let kpis: String = page
        .counts
        .iter()
        .map(|(k, v)| format!("<li><b>{v}</b>{}</li>", esc(&k.replace('_', " "))))
        .collect();
    let jump = format!(
        "<a href=\"#h-blockers\">Blockers ({})</a> · <a href=\"#h-next\">Next ({})</a> · <a href=\"#h-done\">Done ({})</a>",
        page.blockers.len(),
        page.next.len(),
        page.done.len()
    );
    let verdict = if page.blockers.is_empty() {
        "OK: nothing blocks"
    } else {
        "Blocked: fix the blockers first"
    };
    let title = esc(TITLE);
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
    html.push_str(&format!(
        "<p class=\"status status-{}\" role=\"status\"><strong>Verdict:</strong> {verdict}</p>",
        page.status()
    ));
    html.push_str(&format!(
        "<p class=\"headline\">{}</p>",
        esc(&page.headline)
    ));
    html.push_str(&format!("<p class=\"small jump\">{jump}</p>"));
    html.push_str(&format!("<ul class=\"kpis\">{kpis}</ul>"));
    html.push_str(&section(
        "Blockers",
        "blockers",
        &page.blockers,
        "No blockers.",
    ));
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

fn s(text: &str, terms: &[String]) -> Json {
    Json::Str(clean(text, terms))
}

/// `report._clean`: `privacy.redact(" ".join(text.split()))[:300]`.
fn clean(text: &str, terms: &[String]) -> String {
    let joined = text
        .split(py_space)
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    careerbrew_policy::outputs::redact(&joined, terms)
        .chars()
        .take(300)
        .collect()
}

fn items(list: &[Item], fields: &[&str], terms: &[String]) -> Json {
    Json::Array(
        list.iter()
            .map(|it| {
                Json::Object(
                    fields
                        .iter()
                        .map(|f| {
                            let value = match *f {
                                "command" => &it.command,
                                "evidence" => &it.evidence,
                                "id" => &it.id,
                                "label" => &it.label,
                                _ => &it.why,
                            };
                            ((*f).to_owned(), s(value, terms))
                        })
                        .collect(),
                )
            })
            .collect(),
    )
}

/// `json.dumps({**summary(r, page), "seq": seq}, indent=1, sort_keys=True)`.
fn summary_json(page: &Page, at: &str, id: &str, path: &str, seq: i64, terms: &[String]) -> String {
    let mut counts: Vec<(String, Json)> = page
        .counts
        .iter()
        .map(|(k, v)| ((*k).to_owned(), Json::Number(v.to_string())))
        .collect();
    counts.sort_by(|a, b| a.0.cmp(&b.0));
    let pairs = vec![
        ("at".to_owned(), Json::Str(at.to_owned())),
        (
            "blockers".to_owned(),
            items(&page.blockers, &["command", "id", "label", "why"], terms),
        ),
        ("commands".to_owned(), Json::Array(vec![s(COMMAND, terms)])),
        ("counts".to_owned(), Json::Object(counts)),
        (
            "done".to_owned(),
            items(&page.done, &["command", "evidence", "id", "label"], terms),
        ),
        ("headline".to_owned(), s(&page.headline, terms)),
        ("id".to_owned(), Json::Str(id.to_owned())),
        (
            "next".to_owned(),
            items(&page.next, &["command", "id", "label"], terms),
        ),
        ("page".to_owned(), Json::Str(path.to_owned())),
        ("personal".to_owned(), Json::Bool(true)),
        ("run".to_owned(), Json::Str(RUN.to_owned())),
        ("seq".to_owned(), Json::Number(seq.to_string())),
        ("sources".to_owned(), sources_json(&page.sources, terms)),
        ("status".to_owned(), Json::Str(page.status().to_owned())),
        ("title".to_owned(), s(TITLE, terms)),
    ];
    crate::render::py_dumps(&Json::Object(pairs))
}

fn sources_json(sources: &[SourceCount], terms: &[String]) -> Json {
    let number = |n: i64| Json::Number(n.to_string());
    Json::Array(
        sources
            .iter()
            .map(|source| {
                let mut pairs = vec![("id".to_owned(), s(&source.id, terms))];
                match source.count {
                    Some((new, total)) => {
                        pairs.push(("new".to_owned(), number(new)));
                        pairs.push(("total".to_owned(), number(total)));
                    }
                    None => pairs.push(("failed".to_owned(), Json::Bool(true))),
                }
                Json::Object(pairs)
            })
            .collect(),
    )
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

#[cfg(test)]
mod memory_tests {
    use super::memory_parts;

    #[test]
    fn the_report_names_written_and_removed_memory_notes() {
        let want = [
            "3 note(s) written to 2 project(s)",
            "1 note(s) of events now personal removed",
        ];
        assert_eq!(memory_parts(3, 2, 1), want);
    }
}
