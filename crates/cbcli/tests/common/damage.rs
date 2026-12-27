//! Damaged copies of one input file, run through live Python and Rust (#2073).
//! The rule: Rust hands over (exit 64) or refuses by name with nothing
//! written, or it gives Python's exit code, output, events and saved files.
use crate::common::{self, Home, Observed, Side};
use careerbrew_vault::{atomic, canon::Canon, json_yaml, synthetic::key_for_data};
use regex::Regex;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{LazyLock, Mutex};

/// The keys of one map that are damaged one by one.
const KEYS: usize = 12;
/// How far down a value the damage goes.
const DEPTH: usize = 5;
/// The share of the damaged copies one run takes, when
/// `BROKEN_INPUTS_SHARD` (`i/n`) does not say: a sample. The hosted
/// `broken-inputs` parts set it and take every copy between them.
const SHARD: &str = "1/32";
/// `checkup` takes about a minute, so it gets this many copies, spread
/// over the files it reads.
const CHECKUP_COPIES: usize = 24;

/// Python writes each path it opens or asks about to `CAREERBREW_READ_LOG`.
/// `path.exists()` is a `stat`, which no audit event reports.
const READ_LOG: &str = r#"import os, sys
_path = os.environ.get("CAREERBREW_READ_LOG")
if _path:
    _log = os.open(_path, os.O_WRONLY | os.O_APPEND | os.O_CREAT, 0o600)

    def _note(path):
        if isinstance(path, (str, os.PathLike)):
            os.write(_log, (os.fsdecode(path) + "\n").encode("utf-8", "replace"))

    def _hook(event, args):
        if event == "open":
            _note(args[0])

    def _wrap(real):
        def _stat(path, *args, **kwargs):
            _note(path)
            return real(path, *args, **kwargs)
        return _stat

    os.stat, os.lstat = _wrap(os.stat), _wrap(os.lstat)
    sys.addaudithook(_hook)
"#;

pub enum Damage {
    /// A text, sealed when the app seals the file.
    Text(Vec<u8>),
    /// Bytes as they are on the disk.
    Raw(Vec<u8>),
    Folder,
    NoRead,
    Gone,
    FolderNoRead,
    FolderGone,
    /// The good home as it is: the control.
    Nothing,
}

/// One command of the list, with the files it needs beyond the used home.
pub struct Case {
    /// The name in the tables and in `known.csv`.
    pub name: &'static str,
    /// `{home}` stands for the home folder.
    pub args: &'static [&'static str],
    /// Files of the data root that only this case holds.
    pub files: &'static [(&'static str, &'static str)],
    /// The one data-root file to damage; empty for every file read.
    pub only: &'static str,
}

pub fn args(home: &Home, case: &Case) -> Vec<String> {
    let folder = home.home.display().to_string();
    case.args
        .iter()
        .map(|word| word.replace("{home}", &folder))
        .collect()
}

pub fn words(list: &[String]) -> Vec<&str> {
    list.iter().map(String::as_str).collect()
}

fn live(home: &Home) -> &Path {
    home.home.parent().unwrap()
}

fn mode(path: &Path) -> Option<u32> {
    fs::symlink_metadata(path)
        .ok()
        .map(|meta| meta.permissions().mode() & 0o777)
}

fn open_up(dir: &Path) {
    if mode(dir) == Some(0) {
        let _ = fs::set_permissions(dir, fs::Permissions::from_mode(0o700));
    }
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() && !path.is_symlink() {
            open_up(&path);
        }
    }
}

/// Opens the folders of mode 0 when a thread ends, also by a panic.
struct Reopen<'a>(&'a Home);

impl Drop for Reopen<'_> {
    fn drop(&mut self) {
        open_up(live(self.0));
    }
}

/// Gives back the rights a damage took, then restores the good home.
fn reset(home: &Home) {
    open_up(live(home));
    common::restore(home);
}

#[derive(Clone, PartialEq)]
enum Node {
    Folder,
    Unreadable,
    File(Vec<u8>),
}

/// Every folder and file of the data root and the home folder, with its
/// bytes. The event log is compared as events. An empty lock holds nothing.
fn tree(home: &Home) -> BTreeMap<String, Node> {
    fn walk(root: &Path, dir: &Path, out: &mut BTreeMap<String, Node>) {
        for entry in fs::read_dir(dir).into_iter().flatten() {
            let path = entry.unwrap().path();
            let name = path.strip_prefix(root).unwrap().display().to_string();
            // The hand-over log is Rust's own count, not a saved user file.
            if name.contains("state/careerbrew/handovers") {
                continue;
            }
            if path.is_dir() && !path.is_symlink() {
                let node = match fs::read_dir(&path) {
                    Ok(_) => Node::Folder,
                    Err(_) => Node::Unreadable,
                };
                out.insert(format!("{name}/"), node);
                walk(root, &path, out);
            } else if !name.ends_with("logs/events.jsonl") {
                match fs::read(&path) {
                    Ok(bytes) if bytes.is_empty() && name.ends_with(".lock") => {}
                    Ok(bytes) => {
                        out.insert(name, Node::File(bytes));
                    }
                    Err(_) => {
                        out.insert(name, Node::Unreadable);
                    }
                }
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(live(home), live(home), &mut out);
    out
}

/// A new id differs on each run.
fn masked(text: &str) -> String {
    static ID: LazyLock<Regex> = LazyLock::new(|| {
        // Random ids, a clock in seconds since 1970, and the `card_id` a new
        // card takes from the clock in milliseconds. Whole words only: a
        // SHA-256 is compared as it is.
        Regex::new(r#"\b(?:[0-9a-f]{32}|[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}|1[0-9]{9}\.[0-9]+)\b|"card_id": ?1[0-9]{12}\b"#)
            .unwrap()
    });
    ID.replace_all(text, "<id>").into_owned()
}

fn sealed(raw: &[u8]) -> bool {
    raw.starts_with(b"CBV1\n") || raw.starts_with(b"gAAAAA")
}

fn key(home: &Home) -> String {
    key_for_data(&home.data, Path::new(&home.key), false).unwrap()
}

/// The plain bytes of a saved file, sealed or not.
fn plain(key: &str, raw: &[u8]) -> Vec<u8> {
    if !sealed(raw) {
        return raw.to_vec();
    }
    careerbrew_vault::open(Some(key), raw).unwrap_or_else(|_| raw.to_vec())
}

/// A command run restarts the company telemetry cursor after a no: it writes
/// the real time and the end of the side's own event log. Only a record with
/// such a time is masked: the sample's time ends in `+00:00`, not `Z`.
fn without_cursor(text: &str) -> String {
    static SINCE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#""since": "\d{4}-\d\d-\d\dT\d\d:\d\d:\d\dZ""#).unwrap());
    static OFFSET: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#""offset": \d+"#).unwrap());
    if !SINCE.is_match(text) {
        return text.to_owned();
    }
    let text = SINCE.replace(text, r#""since": "<now>""#);
    OFFSET.replace(&text, r#""offset": "<end>""#).into_owned()
}

/// The tree with each sealed file opened: the compare of two runs.
fn opened(key: &str, tree: BTreeMap<String, Node>) -> BTreeMap<String, Node> {
    tree.into_iter()
        .map(|(name, node)| {
            let node = match node {
                Node::File(raw) => {
                    let mut bytes = match String::from_utf8(plain(key, &raw)) {
                        Ok(text) if name.ends_with("telemetry-hec.json") => {
                            without_cursor(&masked(&text)).into_bytes()
                        }
                        Ok(text) => masked(&text).into_bytes(),
                        Err(binary) => binary.into_bytes(),
                    };
                    if sealed(&raw) {
                        bytes.splice(0..0, *b"sealed ");
                    }
                    Node::File(bytes)
                }
                other => other,
            };
            (name, node)
        })
        .collect()
}

/// The first paths that the two trees hold differently.
fn apart(left: &BTreeMap<String, Node>, right: &BTreeMap<String, Node>) -> String {
    let names: BTreeSet<String> = left
        .keys()
        .chain(right.keys())
        .filter(|name| left.get(*name) != right.get(*name))
        .map(|name| masked(name))
        .collect();
    let first: Vec<&str> = names.iter().take(3).map(String::as_str).collect();
    first.join(";")
}

/// Every file a command could read, as paths under `live`.
fn universe(home: &Home, case: &Case) -> BTreeSet<PathBuf> {
    let data = home.data.strip_prefix(live(home)).unwrap().to_owned();
    let mut files: BTreeSet<PathBuf> = tree(home)
        .into_iter()
        .filter(|(name, node)| matches!(node, Node::File(_)) && !name.ends_with(".lock"))
        .map(|(name, _)| PathBuf::from(name))
        .filter(|path| path.starts_with(&data))
        .collect();
    // The files the arguments name, outside the data root.
    files.extend(
        args(home, case)
            .iter()
            .map(PathBuf::from)
            .filter(|path| path.is_absolute() && path.is_file())
            .map(|path| path.strip_prefix(live(home)).unwrap().to_owned()),
    );
    files
}

fn data_file(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| ["json", "jsonl", "yaml", "yml", "md", "txt"].contains(&e))
}

/// The files either side reads: those Python opens or asks about, also when
/// the good home does not hold them, and those whose loss changes what Rust
/// answers.
/// The cases whose good home ends with another exit code than 0 by design.
// `checkup`: the used home holds a stale project source, so 1 of its checks
// fails. Every check still runs and reads its files.
// `day.end`: the used home holds running sessions, so the day is not over.
const GOOD_EXIT: &[(&str, i32)] = &[("checkup", 1), ("day.end", 1)];

/// A good home that hands over or is refused does not reach what the case
/// tests, so every damaged copy would pass.
fn assert_served(case: &Case, good: &common::Observed) {
    let want = GOOD_EXIT
        .iter()
        .find(|(name, _)| *name == case.name)
        .map_or(0, |(_, code)| *code);
    assert_eq!(
        good.code,
        Some(want),
        "{}: exit code of the good home; it says: {}",
        case.name,
        good.stdout
    );
}

fn read_by(home: &Home, case: &Case) -> Vec<PathBuf> {
    let argv = args(home, case);
    let folder = tempfile::tempdir().unwrap();
    fs::write(folder.path().join("sitecustomize.py"), READ_LOG).unwrap();
    let log = folder.path().join("opened");
    reset(home);
    let all = universe(home, case);
    common::observe_configured(home, &words(&argv), &Side::Python, |cmd| {
        if case.name == "checkup" {
            cmd.current_dir(&home.home);
        }
        let path = format!("{}:{}", common::model_guard(), folder.path().display());
        cmd.env("PYTHONPATH", path).env("CAREERBREW_READ_LOG", &log);
    });
    let data = home.data.strip_prefix(live(home)).unwrap();
    let asked: BTreeSet<PathBuf> = fs::read_to_string(&log)
        .expect("the read log is empty")
        .lines()
        .filter_map(|line| Path::new(line).strip_prefix(live(home)).ok())
        .map(Path::to_owned)
        .collect();
    reset(home);
    let mut out: Vec<PathBuf> = asked
        .iter()
        .filter(|rel| {
            rel.starts_with(data)
                && !rel.starts_with(data.join("logs"))
                && data_file(rel)
                && !live(home).join(rel).exists()
        })
        .cloned()
        .collect();
    let probe = || {
        common::observe_configured(home, &words(&argv), &Side::Native, |cmd| {
            if case.name == "checkup" {
                cmd.current_dir(&home.home);
            }
        })
    };
    let good = probe();
    println!("{}: the good home gives Rust {:?}", case.name, good.code);
    assert_served(case, &good);
    out.extend(all.into_iter().filter(|rel| {
        if asked.contains(rel) {
            return true;
        }
        reset(home);
        apply(home, &live(home).join(rel), &Damage::NoRead, false);
        let got = probe();
        (got.code, got.stdout) != (good.code, good.stdout.clone())
    }));
    out.sort();
    if recording() {
        record(&format!("reads:{}", case.name), serde_json::json!(out));
    }
    out
}

fn value(json: &str) -> Canon {
    json_yaml::json_read(json).unwrap()
}

fn key_name(key: &Canon) -> String {
    match key {
        Canon::Str(s) | Canon::Date(s) | Canon::DateTime(s) => s.clone(),
        Canon::Int(n) => n.to_string(),
        other => format!("{other:?}"),
    }
}

/// The day at the start of a date or a time.
fn day(text: &str) -> Option<&str> {
    text.get(..10).filter(|day| {
        day.bytes().enumerate().all(|(at, c)| {
            if at == 4 || at == 7 {
                c == b'-'
            } else {
                c.is_ascii_digit()
            }
        })
    })
}

/// The values that stand for a hand edit of one leaf or container.
fn replacements(node: &Canon, yaml: bool) -> Vec<(&'static str, Canon)> {
    let mut out = vec![
        ("null", Canon::Null),
        ("number", value("7")),
        ("zero", value("0")),
        ("false", value("false")),
        ("text", Canon::Str("sample".into())),
        ("empty list", Canon::List(Vec::new())),
        ("empty map", Canon::Map(Vec::new())),
        ("huge number", value("100000000000000000000")),
    ];
    match node {
        Canon::Map(pairs) => out.push((
            "list in place of a map",
            Canon::List(pairs.iter().map(|(_, v)| v.clone()).collect()),
        )),
        Canon::List(items) => out.push((
            "map in place of a list",
            Canon::Map(
                items
                    .iter()
                    .enumerate()
                    .map(|(at, v)| (Canon::Str(at.to_string()), v.clone()))
                    .collect(),
            ),
        )),
        Canon::Str(s) | Canon::Date(s) | Canon::DateTime(s) => {
            if let Some(day) = day(s) {
                // YAML writes a date value with no quotes.
                if yaml {
                    out.push(("date with no quotes", Canon::Date(day.to_owned())));
                }
                out.push(("date in quotes", Canon::Str(day.to_owned())));
                out.push(("small z", Canon::Str(format!("{day}T08:55:00z"))));
                out.push(("second 60", Canon::Str(format!("{day}T08:54:60+00:00"))));
            }
        }
        _ => {}
    }
    out.retain(|(_, new)| new != node);
    out
}

/// Entries that look alike are damaged once.
fn signature(node: &Canon) -> Option<String> {
    match node {
        Canon::Map(pairs) if !pairs.is_empty() => {
            Some(pairs.iter().map(|(k, _)| key_name(k) + ",").collect())
        }
        _ => None,
    }
}

/// Each change of one place in a parsed file: its name and the whole value.
fn shapes(node: &Canon, at: &str, yaml: bool, depth: usize) -> Vec<(String, Canon)> {
    let named = |what: &str| match at {
        "" => what.to_owned(),
        at => format!("{at}: {what}"),
    };
    let mut out: Vec<(String, Canon)> = replacements(node, yaml)
        .into_iter()
        .map(|(what, new)| (named(what), new))
        .collect();
    if depth == DEPTH {
        return out;
    }
    match node {
        Canon::Map(pairs) => {
            let alike = pairs.len() > 1
                && signature(&pairs[0].1).is_some()
                && pairs
                    .iter()
                    .all(|(_, v)| signature(v) == signature(&pairs[0].1));
            let count = if alike { 1 } else { KEYS };
            for (index, (key, child)) in pairs.iter().enumerate().take(count) {
                let name = key_name(key);
                let path = match at {
                    "" => name,
                    at => format!("{at}.{name}"),
                };
                let mut rest = pairs.clone();
                rest.remove(index);
                out.push((format!("{path}: missing"), Canon::Map(rest)));
                for (label, new) in shapes(child, &path, yaml, depth + 1) {
                    let mut pairs = pairs.clone();
                    pairs[index].1 = new;
                    out.push((label, Canon::Map(pairs)));
                }
            }
        }
        Canon::List(items) if !items.is_empty() => {
            for (label, new) in shapes(&items[0], &format!("{at}[0]"), yaml, depth + 1) {
                let mut items = items.clone();
                items[0] = new;
                out.push((label, Canon::List(items)));
            }
        }
        _ => {}
    }
    out
}

/// The damaged copies of a file whose plain text is `text`. A file that the
/// good home does not hold has no text.
pub fn damages(name: &str, text: Option<&str>, seal: bool) -> Vec<(String, Damage)> {
    let mut out: Vec<(String, Damage)> = Vec::new();
    for (label, bytes) in [
        ("empty", &b""[..]),
        ("not JSON or YAML", b"{]: [\n"),
        ("null", b"null\n"),
        ("a number", b"7\n"),
        ("a text", b"\"sample\"\n"),
        ("a list", b"[1]\n"),
        ("a map", b"{\"sample\": 1}\n"),
        ("not UTF-8", b"\xff\xfe\x00\x81\n"),
    ] {
        out.push((label.to_owned(), Damage::Text(bytes.to_vec())));
        if seal && ["empty", "not JSON or YAML", "not UTF-8"].contains(&label) {
            out.push((format!("raw {label}"), Damage::Raw(bytes.to_vec())));
        }
    }
    out.push(("a folder".into(), Damage::Folder));
    let Some(text) = text else {
        return out;
    };
    out.push(("no read permission".into(), Damage::NoRead));
    out.push(("absent".into(), Damage::Gone));
    out.push((
        "folder with no read permission".into(),
        Damage::FolderNoRead,
    ));
    out.push(("folder absent".into(), Damage::FolderGone));
    let mut add = |label: String, text: String| out.push((label, Damage::Text(text.into_bytes())));
    if name.ends_with(".json") {
        if let Ok(root) = json_yaml::json_read(text) {
            for (label, shape) in shapes(&root, "", false, 0) {
                add(label, json_yaml::json_write(&shape).unwrap());
            }
            if let (Canon::Map(pairs), Some(rest)) = (&root, text.trim_start().strip_prefix('{')) {
                if let Some((key, _)) = pairs.first() {
                    let key = serde_json::to_string(&key_name(key)).unwrap();
                    add("duplicate key".into(), format!("{{{key}: null, {rest}"));
                }
            }
        }
    } else if name.ends_with(".yaml") || name.ends_with(".yml") {
        if let Ok(root) = json_yaml::yaml_read(text) {
            for (label, shape) in shapes(&root, "", true, 0) {
                add(label, json_yaml::yaml_write(&shape).unwrap());
            }
            if let Canon::Map(pairs) = &root {
                if let Some((key, _)) = pairs.first() {
                    let line = format!("{}\n{}: null\n", text.trim_end(), key_name(key));
                    add("duplicate key".into(), line);
                }
            }
        }
    } else if name.ends_with(".jsonl") {
        // The first record stands for every record of the file.
        let (first, rest) = text.split_once('\n').unwrap_or((text, ""));
        if let Ok(root) = json_yaml::json_read(first) {
            for (label, shape) in shapes(&root, "", false, 0) {
                let line = json_yaml::json_line(&shape).unwrap();
                add(label, format!("{}\n{rest}", line.trim_end()));
            }
        }
    }
    out
}

/// Puts `damage` at `path`.
fn apply(home: &Home, path: &Path, damage: &Damage, seal: bool) {
    let folder = path.parent().unwrap();
    // The data root and the home folder hold every other file too.
    let shared = folder == home.data || folder == home.home;
    match damage {
        Damage::Text(bytes) | Damage::Raw(bytes) => {
            fs::create_dir_all(folder).unwrap();
            if seal && matches!(damage, Damage::Text(_)) {
                let token = careerbrew_vault::seal(&key(home), bytes).unwrap();
                atomic::write_bytes(path, &token).unwrap();
            } else {
                atomic::write_bytes(path, bytes).unwrap();
            }
        }
        Damage::Folder => {
            let _ = fs::remove_file(path);
            fs::create_dir_all(path).unwrap();
        }
        Damage::NoRead => {
            // The home may lack the file: then it holds an empty one.
            if !path.exists() {
                fs::create_dir_all(folder).unwrap();
                fs::write(path, b"").unwrap();
            }
            fs::set_permissions(path, fs::Permissions::from_mode(0o0)).unwrap();
        }
        Damage::Gone => {
            let _ = fs::remove_file(path);
        }
        Damage::FolderNoRead if !shared => {
            // The home may lack the folder of a sampled file.
            fs::create_dir_all(folder).unwrap();
            fs::set_permissions(folder, fs::Permissions::from_mode(0o0)).unwrap();
        }
        Damage::FolderGone if !shared => {
            let _ = fs::remove_dir_all(folder);
        }
        Damage::FolderNoRead | Damage::FolderGone | Damage::Nothing => {}
    }
}

fn code(got: &Observed) -> String {
    got.code.map_or("signal".into(), |c| c.to_string())
}

fn short(got: &Observed) -> String {
    let line: String = got
        .stdout
        .lines()
        .next()
        .unwrap_or_default()
        .chars()
        .take(70)
        .collect();
    format!("{} {line}", code(got)).replace('|', "/")
}

/// One damaged copy that the two sides treat differently.
pub struct Difference {
    pub command: &'static str,
    pub file: String,
    pub damage: String,
    /// The exit codes and what differs, as `known.csv` holds it.
    pub outcome: String,
    python: String,
    rust: String,
}

impl Difference {
    pub fn row(&self) -> String {
        format!(
            "| {} | {} | {} | {} | {} | {} |",
            self.command, self.file, self.damage, self.outcome, self.python, self.rust
        )
    }
}

fn events(got: &Observed) -> Vec<String> {
    got.events.iter().map(|row| masked(row)).collect()
}

/// Runs one damaged copy on both sides. `None` means they keep the rule.
/// Returns the outcome, Python's answer and Rust's answer.
/// Runs the command from the made-up home folder, not from the checkout.
fn away(home: &Home, cmd: &mut std::process::Command) {
    // Python runs in the made-up home: a file there is not a module.
    cmd.current_dir(&home.home)
        .env("PYTHONSAFEPATH", "1")
        .env("PYTHONNOUSERSITE", "1")
        // Python asks the binary for its due-check lines.
        .env(
            "CAREERBREW_NATIVE_BIN",
            env!("CARGO_BIN_EXE_careerbrew-native"),
        );
}

fn digest(home: &Home, text: &str) -> String {
    let text = masked(text)
        .replace(live(home).to_str().unwrap(), "<live>")
        .replace(common::repo().to_str().unwrap(), "<repo>");
    careerbrew_day::sha256_hex(&text)
}

fn input(home: &Home, argv: &[&str], path: &Path, damage: &Damage, seal: bool) -> String {
    let rel = path.strip_prefix(live(home)).unwrap();
    let kind = match damage {
        Damage::Text(_) => "text",
        Damage::Raw(_) => "raw",
        Damage::Folder => "folder",
        Damage::NoRead => "denied",
        Damage::Gone => "gone",
        Damage::FolderNoRead => "parent-denied",
        Damage::FolderGone => "parent-gone",
        Damage::Nothing => "good",
    };
    let payload = match damage {
        Damage::Text(bytes) | Damage::Raw(bytes) => match std::str::from_utf8(bytes) {
            Ok(text) => text.replace(live(home).to_str().unwrap(), "<live>"),
            Err(_) => format!("{bytes:?}"),
        },
        _ => String::new(),
    };
    let args = argv
        .join("\0")
        .replace(live(home).to_str().unwrap(), "<live>");
    let signature = serde_json::to_string(&(args, kind, seal, payload)).unwrap();
    format!(
        "{}:{}:{}",
        home.fixture,
        rel.display(),
        careerbrew_day::sha256_hex(&signature)
    )
}

/// Day end saves the actual write minute of the PM edit or the day log.
/// Replace it only when the saved field agrees with that file's mtime.
fn end_record(home: &Home, text: &str) -> String {
    let raw = text.strip_prefix("sealed ").unwrap_or(text);
    let Ok(record) = serde_json::from_str::<serde_json::Value>(raw) else {
        return text.into();
    };
    let pm = &record["end"]["pm"];
    let file = if pm["edited"] == true {
        "day/pm-2026-12-03.md"
    } else {
        "day/log-2026-12-03.md"
    };
    let Ok(stamp) =
        careerbrew_day::log_parts::written_at(&home.data.join(file), chrono_tz::America::New_York)
    else {
        return text.into();
    };
    if stamp.is_empty() || pm["updated_at"] != stamp {
        return text.into();
    }
    text.replace(
        &format!(r#""updated_at": "{stamp}""#),
        r#""updated_at": "<mtime>""#,
    )
}

/// Compare the changes, including deletions and the seal marker, against
/// each run's own restored home. The synthetic key and Git metadata vary.
fn changes(
    home: &Home,
    key: &str,
    before: BTreeMap<String, Node>,
    after: BTreeMap<String, Node>,
) -> BTreeMap<String, String> {
    let files = |tree| {
        let mut files = opened(key, tree);
        files.retain(|_, node| *node != Node::Folder);
        files
    };
    let old = files(before);
    let new = files(after);
    let mut changed = BTreeMap::new();
    for name in old.keys().chain(new.keys()) {
        if old.get(name) == new.get(name) {
            continue;
        }
        let value = match new.get(name) {
            None => "absent".into(),
            Some(Node::Unreadable) => "unreadable".into(),
            Some(Node::Folder) => unreachable!(),
            Some(Node::File(bytes)) => match std::str::from_utf8(bytes) {
                Ok(text)
                    if home.fixture == "day.end" && name == "records/day/work-2026-12-03.json" =>
                {
                    digest(home, &end_record(home, text))
                }
                Ok(text) => digest(home, text),
                Err(_) => careerbrew_day::sha256_hex(&format!("{bytes:?}")),
            },
        };
        changed.insert(masked(name), value);
    }
    changed
}

type Answer = (Option<i32>, String, String, BTreeMap<String, String>);

fn answer(
    home: &Home,
    got: &Observed,
    key: &str,
    before: BTreeMap<String, Node>,
    after: BTreeMap<String, Node>,
) -> Answer {
    (
        got.code,
        digest(home, &got.stdout),
        digest(home, &serde_json::to_string(&events(got)).unwrap()),
        changes(home, key, before, after),
    )
}

fn recording() -> bool {
    std::env::var("CAREERBREW_STEP_RECORD").as_deref()
        == Ok("58dc01c8a3fecd46336dd1c3c5a0012a3809b2b1")
        && std::env::var_os("DAMAGE_OUTPUT").is_some()
}

fn record(name: &str, result: serde_json::Value) {
    use std::io::Write;
    static LOCK: Mutex<()> = Mutex::new(());
    let _guard = LOCK.lock().unwrap();
    let path = std::env::var_os("DAMAGE_OUTPUT").unwrap();
    let mut file = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .unwrap();
    writeln!(
        file,
        "{}",
        serde_json::json!({"key": name, "value": result})
    )
    .unwrap();
}

fn differs(
    home: &Home,
    argv: &[&str],
    path: &Path,
    damage: &Damage,
    seal: bool,
) -> Option<(String, String, String)> {
    let prepare = || {
        reset(home);
        apply(home, path, damage, seal);
    };
    prepare();
    let key = key(home);
    let before = tree(home);
    if recording() {
        let python = common::observe_configured(home, argv, &Side::Python, |cmd| away(home, cmd));
        record(
            &input(home, argv, path, damage, seal),
            serde_json::json!(answer(home, &python, &key, before, tree(home))),
        );
        if matches!(damage, Damage::Nothing) {
            prepare();
            let native =
                common::observe_configured(home, argv, &Side::Native, |cmd| away(home, cmd));
            let clean = |s: &str| {
                s.replace(common::repo().to_str().unwrap(), "<repo>")
                    .replace(
                        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                            .join("../..")
                            .canonicalize()
                            .unwrap()
                            .to_str()
                            .unwrap(),
                        "<repo>",
                    )
                    .replace(live(home).to_str().unwrap(), "<live>")
            };
            let a = clean(&python.stdout);
            let b = clean(&native.stdout);
            for (i, (one, two)) in a.lines().zip(b.lines()).enumerate() {
                if one != two {
                    println!("different row {} {i}: {one:?} vs {two:?}", home.fixture);
                }
            }
            println!(
                "control {} lines {} {}, events equal {}",
                home.fixture,
                a.lines().count(),
                b.lines().count(),
                events(&python) == events(&native)
            );
        }
        return None;
    }
    // Observed keeps stdout only. Check the new stderr contract before
    // converting to the legacy comparison shape.
    let mut cmd = std::process::Command::new(env!("CARGO_BIN_EXE_careerbrew-native"));
    cmd.args(argv);
    common::base(&mut cmd, home);
    away(home, &mut cmd);
    let output = cmd.output().unwrap();
    let message = String::from_utf8_lossy(&output.stderr);
    let named = output.status.code() == Some(1)
        && output.stdout.is_empty()
        && message.lines().count() == 1
        && path
            .strip_prefix(&home.data)
            .is_ok_and(|rel| message.starts_with(&format!("error: {}, ", rel.display())))
        && (message.contains(", line ") || message.contains(", item "))
        && message.contains(" (fix: ")
        && message.ends_with("). Nothing was changed.\n");
    let rust = common::observation(home, output);
    let after = tree(home);
    let unwritten = before == after;
    let quiet = rust
        .events
        .iter()
        .all(|row| row.contains("cli.native_unsupported"));
    if rust.code == Some(64) && rust.stdout.is_empty() && unwritten && quiet {
        return None;
    }
    // The work-day commands say what to restore in their own words.
    let work_day = rust.code == Some(2)
        && rust
            .stdout
            .contains("Restore the work-day record or repair its lock path");
    if (work_day || common::named_refusal(&rust) || (named && quiet)) && unwritten {
        return None;
    }
    let saved = opened(&key, after);
    prepare();
    let python = common::observe_configured(home, argv, &Side::Python, |cmd| away(home, cmd));
    let mut what = Vec::new();
    let mut detail = String::new();
    if rust.code == Some(64) {
        what.push(if unwritten {
            "events".to_owned()
        } else {
            format!("wrote[{}]", apart(&opened(&key, before), &saved))
        });
    } else {
        if python.code != rust.code || masked(&python.stdout) != masked(&rust.stdout) {
            what.push("output".to_owned());
        }
        if events(&python) != events(&rust) {
            what.push("events".to_owned());
        }
        // An empty folder holds nothing: only the files count here.
        let files = |mut tree: BTreeMap<String, Node>| {
            tree.retain(|_, node| *node != Node::Folder);
            tree
        };
        let saved = files(saved);
        let other = files(opened(&key, tree(home)));
        if other != saved {
            what.push(format!("files[{}]", apart(&other, &saved)));
        }
        if matches!(damage, Damage::Nothing) && !what.is_empty() {
            detail = control(&python, &rust, &other, &saved);
        }
        if what.is_empty() {
            return None;
        }
    }
    let mut outcome = format!(
        "py={} rust={} {}",
        code(&python),
        code(&rust),
        what.join("+")
    );
    outcome.push_str(&detail);
    Some((outcome, short(&python), short(&rust)))
}

/// A difference of the good home hides every other one: print it whole, and
/// give a hash of what differs, so a known row fails when the details change.
fn control(
    python: &common::Observed,
    rust: &common::Observed,
    python_files: &BTreeMap<String, Node>,
    rust_files: &BTreeMap<String, Node>,
) -> String {
    println!(
        "control Python:\n{}control Rust:\n{}",
        python.stdout, rust.stdout
    );
    let (left, right) = (masked(&python.stdout), masked(&rust.stdout));
    let only = |one: &str, other: &str| -> String {
        let other: BTreeSet<&str> = other.lines().collect();
        one.lines().filter(|line| !other.contains(line)).collect()
    };
    let mut apart = format!("{}|{}", only(&left, &right), only(&right, &left));
    let text = |node: Option<&Node>| match node {
        Some(Node::File(bytes)) => String::from_utf8_lossy(bytes).into_owned(),
        Some(_) => "(folder or unreadable)".into(),
        None => "(absent)".into(),
    };
    for name in python_files
        .keys()
        .chain(rust_files.keys())
        .collect::<BTreeSet<_>>()
    {
        let (was, is) = (python_files.get(name), rust_files.get(name));
        if was != is {
            println!(
                "control {name}\n Python: {}\n Rust: {}",
                text(was),
                text(is)
            );
            apart.push_str(&format!("|{}|{}", text(was), text(is)));
        }
    }
    format!(" detail={:016x}", fnv(&apart))
}

/// A small valid copy of each file the commands read that the used home
/// lacks, so that its fields are damaged too. The home itself stays without
/// them: native hands over a home with a file it does not know.
const SAMPLES: &str = include_str!("../broken_inputs/samples.json");

fn samples() -> &'static BTreeMap<String, String> {
    static ALL: LazyLock<BTreeMap<String, String>> =
        LazyLock::new(|| serde_json::from_str(SAMPLES).unwrap());
    &ALL
}

fn sample(home: &Home, path: &Path) -> Option<String> {
    let name = path.strip_prefix(&home.data).ok()?.display().to_string();
    samples().get(&name).cloned()
}

/// The plain text of a file of the good home, or its sample, and whether it
/// is sealed. A file that is not there yet is sealed as the app would seal it.
fn source(home: &Home, path: &Path) -> (Option<String>, bool) {
    match fs::read(path) {
        Ok(raw) => {
            let text = String::from_utf8(plain(&key(home), &raw)).unwrap_or_default();
            (Some(text), sealed(&raw))
        }
        Err(_) => (
            sample(home, path),
            path.starts_with(&home.data) && !home.data.join(".plaintext").exists(),
        ),
    }
}

/// `day.pm-grade` and `day.send` share the code and the files of `work.focus`,
/// which takes every copy. They take 1 copy in 8, and so do the commands that
/// read most of the home.
fn thinned(command: &str, file: &str, damage: &str) -> bool {
    matches!(
        command,
        "day.pm-grade"
            | "day.send"
            | "day.next"
            | "day.log"
            | "day.run"
            | "day.start"
            | "day.end"
            | "start"
    ) && !fnv(&format!("{file}\n{damage}")).is_multiple_of(8)
}

/// FNV-1a: the same copies on every run, also when a file is added.
fn fnv(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// The share of the copies this run takes.
fn shard() -> (usize, usize) {
    let text = std::env::var("BROKEN_INPUTS_SHARD").unwrap_or_else(|_| SHARD.to_owned());
    let (index, count) = text.split_once('/').expect("BROKEN_INPUTS_SHARD is i/n");
    let (index, count): (usize, usize) = (index.parse().unwrap(), count.parse().unwrap());
    assert!(index >= 1 && index <= count, "BROKEN_INPUTS_SHARD: {text}");
    (index - 1, count)
}

/// The copies of one run, as (file, damage).
pub struct Run {
    /// Every copy the command has, in every shard.
    pub all: Vec<(String, String)>,
    /// The copies this run took.
    pub tried: Vec<(String, String)>,
    pub found: Vec<Difference>,
}

/// Runs every damaged copy of every file the command reads, on `homes`
/// threads, each with its own home.
pub fn run(case: &Case, homes: usize, build: &(dyn Fn() -> Home + Sync)) -> Run {
    let first = build();
    let argv = args(&first, case);
    let data = first.data.strip_prefix(live(&first)).unwrap().to_owned();
    // A difference of the good home would repeat on every copy.
    let control = differs(&first, &words(&argv), &first.data, &Damage::Nothing, false);
    if let Some((outcome, python, rust)) = control {
        let found = Difference {
            command: case.name,
            file: "-".into(),
            damage: "none".into(),
            outcome,
            python,
            rust,
        };
        let control = vec![("-".to_owned(), "none".to_owned())];
        return Run {
            all: control.clone(),
            tried: control,
            found: vec![found],
        };
    }
    let files = if case.only.is_empty() {
        read_by(&first, case)
    } else {
        let argv = args(&first, case);
        reset(&first);
        let good = common::observe(&first, &words(&argv), &Side::Native);
        assert_served(case, &good);
        vec![data.join(case.only)]
    };
    assert!(!files.is_empty(), "{}: reads no file", case.name);
    // A file the home does not hold gets no damaged field. Days without work
    // notes have the shape of the days that have them.
    let lacking: Vec<&PathBuf> = files
        .iter()
        .filter(|rel| !live(&first).join(rel).exists())
        .filter(|rel| sample(&first, &live(&first).join(rel)).is_none())
        .filter(|rel| {
            let name = rel.display().to_string();
            !name.contains("day/work-2026-1")
        })
        .collect();
    assert!(
        !case.only.is_empty() || lacking.is_empty(),
        "{}: add a small valid copy to broken_inputs/samples.json: {lacking:?}",
        case.name
    );
    println!("{} reads: {files:?}", case.name);
    reset(&first);
    let mut work = Vec::new();
    for rel in &files {
        let (text, seal) = source(&first, &live(&first).join(rel));
        for (label, damage) in damages(&rel.display().to_string(), text.as_deref(), seal) {
            work.push((rel.clone(), label, damage, seal));
        }
    }
    let all = work
        .iter()
        .map(|(rel, label, ..)| (rel.display().to_string(), label.clone()))
        .collect();
    work.retain(|(rel, label, ..)| !thinned(case.name, &rel.display().to_string(), label));
    if case.name == "checkup" && work.len() > CHECKUP_COPIES {
        let step = work.len() / CHECKUP_COPIES;
        work = work
            .into_iter()
            .step_by(step)
            .take(CHECKUP_COPIES)
            .collect();
    }
    let (index, count) = shard();
    let work: Vec<_> = work.into_iter().skip(index).step_by(count).collect();
    let next = AtomicUsize::new(0);
    let found = Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        for _ in 0..homes {
            scope.spawn(|| {
                let home = build();
                let _reopen = Reopen(&home);
                let argv = args(&home, case);
                let argv = words(&argv);
                while let Some((rel, label, damage, seal)) =
                    work.get(next.fetch_add(1, Ordering::Relaxed))
                {
                    let path = live(&home).join(rel);
                    // The generated manifest can contain the first home's
                    // absolute path. Each worker must read its own repository.
                    let rebound;
                    let damage = match damage {
                        Damage::Text(bytes) if rel.ends_with("learn/alpha/manifest.json") => {
                            rebound = Damage::Text(match std::str::from_utf8(bytes) {
                                Ok(text) => text
                                    .replace(
                                        live(&first).to_str().unwrap(),
                                        live(&home).to_str().unwrap(),
                                    )
                                    .into_bytes(),
                                Err(_) => bytes.clone(),
                            });
                            &rebound
                        }
                        other => other,
                    };
                    let once = || differs(&home, &argv, &path, damage, *seal);
                    // A second look drops a difference of the real clock.
                    if let Some((outcome, python, rust)) = once().and_then(|_| once()) {
                        found.lock().unwrap().push(Difference {
                            command: case.name,
                            file: rel.display().to_string(),
                            damage: label.clone(),
                            outcome,
                            python,
                            rust,
                        });
                    }
                }
                reset(&home);
            });
        }
    });
    reset(&first);
    let mut found = found.into_inner().unwrap();
    found.sort_by(|a, b| (&a.file, &a.damage).cmp(&(&b.file, &b.damage)));
    let tried = work
        .iter()
        .map(|(rel, label, ..)| (rel.display().to_string(), label.clone()))
        .collect();
    Run { all, tried, found }
}

/// Compare all copies of one file without taking a share of the nightly matrix.
pub fn differences_for_file(home: &Home, case: &Case, file: &str) -> Vec<Difference> {
    let _reopen = Reopen(home);
    let argv = args(home, case);
    let path = home.data.join(file);
    let (text, seal) = source(home, &path);
    damages(file, text.as_deref(), seal)
        .into_iter()
        .filter_map(|(label, copy)| {
            let (outcome, python, rust) = differs(home, &words(&argv), &path, &copy, seal)?;
            Some(Difference {
                command: case.name,
                file: file.to_owned(),
                damage: label,
                outcome,
                python,
                rust,
            })
        })
        .collect()
}

/// Python answers the damaged copy as it answers the good home.
pub const SAME_AS_GOOD: &str = "a double that ignores the damage passes";

/// One past fault: the damage must be among the copies of its file. This shows
/// that Python reacts to it, not that the suite's comparison catches it: a
/// Rust that never looks at the damage (the test double: it gives the answer
/// of the good home) must differ from Python. The real Rust is printed too.
pub fn finds(home: &Home, case: &Case, file: &str, damage: &str) -> Option<String> {
    let argv = args(home, case);
    let argv = words(&argv);
    let path = home.data.join(file);
    reset(home);
    let good = common::observe(home, &argv, &Side::Native);
    reset(home);
    let (text, seal) = source(home, &path);
    let (_, copy) = damages(file, text.as_deref(), seal)
        .into_iter()
        .find(|(label, _)| label == damage)
        .unwrap_or_else(|| panic!("{file}: no damage named {damage}"));
    let real = differs(home, &argv, &path, &copy, seal);
    reset(home);
    apply(home, &path, &copy, seal);
    let python = common::observe_current(home, &argv, &Side::Python);
    if recording() {
        record(
            &format!("fault:{}", input(home, &argv, &path, &copy, seal)),
            serde_json::json!([python.code, digest(home, &python.stdout)]),
        );
    }
    println!(
        "known fault {} {file} [{damage}]: real Rust {}; Python exit {:?}, the double answers exit {:?}",
        case.name,
        real.as_ref().map_or("keeps the rule", |(o, _, _)| o.as_str()),
        python.code,
        good.code,
    );
    reset(home);
    let name = format!("{} {file} [{damage}]", case.name);
    // A hand-over or a refusal would differ from Python on every copy.
    if good.code != Some(0) {
        return Some(format!("{name}: the good home does not succeed"));
    }
    ((python.code, masked(&python.stdout)) == (good.code, masked(&good.stdout)))
        .then(|| format!("{name}: {SAME_AS_GOOD}"))
}
