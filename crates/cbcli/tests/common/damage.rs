//! Damaged copies of one input file, checked against recorded Python (#2073).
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

/// #673 intentional difference: the recorded answers hold plain proof names.
/// Returns the opened tree with them, and each keyed name with its plain one.
fn plain_proofs(
    mut tree: BTreeMap<String, Node>,
) -> (BTreeMap<String, Node>, Vec<(String, String)>) {
    if !tree.keys().any(|name| name.ends_with("work/proofs/id.key")) {
        return (tree, Vec::new());
    }
    tree.retain(|name, _| !name.ends_with("work/proofs/id.key"));
    let text = |node: &Node| match node {
        Node::File(bytes) => std::str::from_utf8(bytes)
            .ok()
            .map(|text| text.strip_prefix("sealed ").unwrap_or(text).to_owned()),
        _ => None,
    };
    let mut rows = String::new();
    let mut snapshots = Vec::new();
    for (name, node) in &tree {
        if name.ends_with("work/proofs/records.jsonl") {
            rows = text(node).unwrap_or_default();
        } else if name.contains("work/proofs/snapshots/") {
            let stem = Path::new(name).file_stem().and_then(|stem| stem.to_str());
            if let (Some(stem), Some(text)) = (stem, text(node)) {
                snapshots.push((stem.to_owned(), text));
            }
        }
    }
    let names = common::plain_proof_names(&rows, &snapshots);
    let tree = tree
        .into_iter()
        .map(|(name, node)| {
            let node = match node {
                Node::File(bytes) => Node::File(match String::from_utf8(bytes) {
                    Ok(text) => common::with_plain_names(&text, &names).into_bytes(),
                    Err(binary) => binary.into_bytes(),
                }),
                other => other,
            };
            (common::with_plain_names(&name, &names), node)
        })
        .collect();
    (tree, names)
}

/// The first paths that the two trees hold differently.
fn apart<T: PartialEq>(left: &BTreeMap<String, T>, right: &BTreeMap<String, T>) -> String {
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

/// The pinned run combined Python's open/stat log with native probes.
/// Keep probing the other files so a new native dependency cannot silently
/// narrow the matrix. A new dependency needs a new recording.
fn read_by(home: &Home, case: &Case) -> Vec<PathBuf> {
    let files: Vec<PathBuf> =
        serde_json::from_value(recorded(&format!("reads:{}", case.name), "read list").clone())
            .unwrap();
    assert!(
        files.iter().all(|path| {
            (path.starts_with("home") || path.starts_with("records"))
                && path
                    .components()
                    .all(|p| matches!(p, std::path::Component::Normal(_)))
        }),
        "invalid recorded input path"
    );
    let argv = args(home, case);
    let probe = || {
        common::observe_configured(home, &words(&argv), &Side::Native, |cmd| {
            if case.name == "checkup" {
                cmd.current_dir(&home.home);
            }
        })
    };
    reset(home);
    let all = universe(home, case);
    let good = probe();
    assert_served(case, &good);
    for rel in all {
        if files.contains(&rel) {
            continue;
        }
        reset(home);
        apply(home, &live(home).join(&rel), &Damage::NoRead, false);
        if case.name == "cards.review" && rel == Path::new("records/goals.yaml") {
            // The native queue reads the study goal before it picks a card.
            // The old recording had no goal read for this command.
            let before = tree(home);
            let got = probe();
            assert_eq!(got.code, Some(64), "unreadable review goal");
            assert!(got.stdout.is_empty() && before == tree(home));
            continue;
        }
        let got = probe();
        assert_eq!(
            (got.code, digest(home, &got.stdout)),
            (good.code, digest(home, &good.stdout)),
            "{}: unrecorded input {}",
            case.name,
            rel.display()
        );
    }
    // The sample check also accepts files that the good run creates.
    files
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

#[test]
fn day_start_replay_keeps_a_second_error_visible() {
    let new = "  warn  python3 missing: Only Python practice exercises need Python 3.\n";
    let old = "  trap  python3 missing: python3 is missing: restore it on PATH or use the project's verified interpreter\n";
    fn replay(text: &str) -> std::borrow::Cow<'_, str> {
        removal_replay("day.start", text)
    }
    assert_eq!(replay(new), old);
    assert_ne!(replay(&new.replace("practice", "other")), old);
    assert_eq!(removal_replay("checkup", new), new);
    for (row, recorded) in common::day_start_rows() {
        assert_eq!(replay(&row), recorded);
        assert_ne!(replay(&row.replace("warn", "fail")), recorded);
    }
}

#[test]
fn checkup_replay_keeps_a_second_error_visible() {
    let (new, old) = common::checkup_architecture();
    assert!(new.starts_with("Rust architecture "));
    assert_eq!(old, new.replacen("Rust", "venv", 1));
    let report = format!("<td>{new}</td>");
    let expected = format!("<td>{old}</td>");
    assert_eq!(removal_replay("checkup", &report), expected);
    assert_ne!(
        removal_replay("checkup", &report.replace("hardware", "software")),
        expected
    );
    assert_eq!(removal_replay("day.start", &report), report);
}

// #2767: preserve the recording's CPU and all surrounding report text.
fn removal_replay<'a>(command: &str, text: &'a str) -> std::borrow::Cow<'a, str> {
    match command {
        "day.start" if text.contains("Only Python practice exercises") => {
            let mut text = text.to_owned();
            for (native, recorded) in common::day_start_rows() {
                text = text.replace(&native, recorded);
            }
            text.into()
        }
        "checkup" if text.contains("Rust architecture ") => {
            let (native, recorded) = common::checkup_architecture();
            text.replace(&native, &recorded).into()
        }
        _ => text.into(),
    }
}

fn digest(home: &Home, text: &str) -> String {
    let text = common::before_question_hours(text);
    let text = masked(&common::before_saved_checks_line(&text))
        .replace(live(home).to_str().unwrap(), "<live>")
        .replace(common::repo().to_str().unwrap(), "<repo>");
    careerbrew_day::sha256_hex(&removal_replay(&home.fixture, &text))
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
            Ok(text) if rel == Path::new("records/changes/snapshot.json") => {
                // #784: sign the recorded company hashes, but damage the live snapshot.
                common::before_784_snapshot(text).replace(live(home).to_str().unwrap(), "<live>")
            }
            Ok(text)
                if home.fixture == "work.proofs.save"
                    && rel == Path::new("records").join(PROOF_STORE) =>
            {
                before_proof_seed(text)
            }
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

pub(super) const PROOF_STORE: &str = "work/proofs/records.jsonl";
const PROOF_SEED: [(&str, &str); 2] = [
    (r#""Built a test suite!""#, r#""Wrote a fixture guide""#),
    (
        r#""claim:built a test suite""#,
        r#""claim:wrote a fixture guide""#,
    ),
];

pub(super) fn proof_with_distinct_claim(text: &str) -> String {
    let row: serde_json::Value = serde_json::from_str(text).unwrap();
    assert_eq!(row["id"], "p1");
    PROOF_SEED.iter().fold(text.to_owned(), |text, (old, new)| {
        assert_eq!(
            text.matches(old).count(),
            1,
            "expected one saved proof field"
        );
        text.replacen(old, new, 1)
    })
}

fn before_proof_seed(text: &str) -> String {
    PROOF_SEED
        .iter()
        .fold(text.to_owned(), |text, (old, new)| text.replace(new, old))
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
        let (mut files, _) = plain_proofs(opened(key, tree));
        files.retain(|name, node| {
            *node != Node::Folder
                // Rust keeps these private links. The tutor public_links suite checks them.
                && !(matches!(home.fixture.as_str(), "cards.grade" | "cards.review")
                    && name == "records/tutor/public-links.json")
        });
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
                Ok(text) if name == "records/changes/snapshot.json" => {
                    digest(home, &common::before_784_snapshot(text))
                }
                Ok(text)
                    if home.fixture == "work.proofs.save"
                        && name.strip_prefix("records/") == Some(PROOF_STORE) =>
                {
                    digest(home, &before_proof_seed(text))
                }
                Ok(text)
                    if home.fixture == "day.end" && name == "records/day/work-2026-12-03.json" =>
                {
                    digest(home, &end_record(home, &common::before_schema(text)))
                }
                Ok(text) if name.starts_with("records/day/work-") => {
                    digest(home, &common::before_schema(text))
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
    control: bool,
) -> Answer {
    let (_, names) = plain_proofs(opened(key, after.clone()));
    let mut stdout = common::with_plain_names(&got.stdout, &names);
    if home.fixture == "day.question.recheck" {
        // The fixture's saved command used to fail to start. The terminal
        // approval tests cover the new refusal before trying to start it.
        stdout = stdout.replace(
            "(no yes for this command on this machine (saved before the update, or on another machine): run careerbrew day question recheck at a terminal)",
            "(recheck could not start (FileNotFoundError))",
        );
    }
    if home.fixture == "cards.review" {
        // The saved interview goal now puts behavioural cards first (#1267).
        const CURRENT: &str =
            "[new] behavioural  (kb-069c1bf33c4f)\nQ: What are your two biggest strengths?\n";
        let rest = stdout.strip_prefix(CURRENT);
        if control {
            assert!(
                rest.is_some(),
                "the interview goal must put the behavioural card first"
            );
        }
        if let Some(rest) = rest {
            stdout = format!(
                "[new] ai  (kb-2ab1ecf056a2)\nQ: How do you evaluate an LLM feature before and after launch?\n{rest}"
            );
        }
    }
    (
        got.code,
        digest(home, &stdout),
        digest(home, &serde_json::to_string(&events(got)).unwrap()),
        changes(home, key, before, after),
    )
}

/// Only the pinned hosted recorder can supply a reference. Fail before
/// running the command if the input is new, even when Rust would refuse it.
fn recorded(name: &str, label: &str) -> &'static serde_json::Value {
    static SUITE: LazyLock<serde_json::Value> = LazyLock::new(|| {
        let path = common::repo().join("crates/cbcli/tests/broken_inputs/answers.json");
        let suite: serde_json::Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
        assert_eq!(
            suite["revision"],
            "58dc01c8a3fecd46336dd1c3c5a0012a3809b2b1"
        );
        suite
    });
    // Many different damaged inputs produce exactly the same answer.
    let index = SUITE["cases"]
        .get(name)
        .and_then(serde_json::Value::as_u64)
        .unwrap_or_else(|| panic!("unrecorded damaged input: {name} ({label})"));
    SUITE["answers"]
        .get(index as usize)
        .expect("invalid answer index")
}

/// The pin spells the singular of companies as "companie" and only
/// notes a change. Verify the new prep marks and action (#2430) before
/// projecting those fields back to the pinned spelling for comparison.
fn company_pivots(
    home: &Home,
    key: &str,
    got: &Observed,
    saved: &mut BTreeMap<String, String>,
) -> String {
    const EVENTS: &str = "records/changes/events.jsonl";
    const MARKS: &str = "records/prep/stale.json";
    let read = |name: &str| {
        let raw = fs::read(live(home).join(name)).unwrap();
        assert!(sealed(&raw));
        String::from_utf8(plain(key, &raw)).unwrap()
    };
    let original = read(EVENTS);
    let mut log = original.clone();
    let mut stdout = got.stdout.clone();
    let mut marks = serde_json::Map::new();
    for line in original.lines() {
        let row: serde_json::Value = serde_json::from_str(line).unwrap();
        assert_ne!(row["kind"], "companie");
        if row["kind"] != "company" {
            continue;
        }
        let id = row["id"].as_str().unwrap();
        let change = row["change"].as_str().unwrap();
        assert!(id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_')));
        let path = common::repo()
            .join("knowledge/companies")
            .join(format!("{id}.yaml"));
        let company =
            careerbrew_setup::value::yaml_read(&fs::read_to_string(path).unwrap()).unwrap();
        let name = company["name"].as_str().unwrap_or(id);
        let action =
            format!("job strategy rebuilt; prep marked stale for {name}; re-check sources");
        assert_eq!(row["action"], action);
        marks.insert(
            name.to_lowercase(),
            serde_json::json!({
                "company": name, "reason": format!("company {change}"), "at": "2026-12-03"
            }),
        );
        stdout = stdout.replace(
            &format!("{change}: company {id} -> {action}"),
            &format!("{change}: companie {id} -> noted"),
        );
        log = log.replace(&action, "noted");
    }
    if !marks.is_empty() {
        let actual: serde_json::Value = serde_json::from_str(&read(MARKS)).unwrap();
        assert_eq!(actual, serde_json::Value::Object(marks));
        assert!(saved.remove(MARKS).is_some());
        let old = log.replace(r#""kind": "company""#, r#""kind": "companie""#);
        saved.insert(EVENTS.into(), digest(home, &format!("sealed {old}")));
    }
    digest(home, &stdout)
}

// Only the mutations that changed from the recorded answer to a refusal.
// Good controls and new fields or damage labels still require exact replay.
fn receipt_reason(fixture: &str, label: &str) -> Option<&'static str> {
    let receipt = match fixture {
        "work.live.status" => false,
        "work.live.status receipt" => true,
        _ => return None,
    };
    let (field, change) = label.split_once(": ")?;
    let number = matches!(change, "huge number" | "number" | "zero");
    let number_or_bool = number || change == "false";
    let container = matches!(change, "empty map" | "empty list");
    let acquired_at = if receipt {
        "acquired.chat"
    } else {
        "acquired.sample"
    };
    let wrong_type = match field {
        _ if field == "checked_at" || field == acquired_at => {
            if matches!(change, "date in quotes" | "second 60" | "small z" | "text") {
                return Some("a time that is not YYYY-MM-DDTHH:MM:SS with Z or an offset");
            }
            number_or_bool || container
        }
        "identity" | "status" | "required[0]" | "stored[0]" => {
            number_or_bool || container || change == "null"
        }
        "required" | "stored" | "failed_sources" if !receipt || field != "failed_sources" => {
            number_or_bool
                || matches!(
                    change,
                    "empty map" | "map in place of a list" | "null" | "text"
                )
        }
        "errors" if !receipt => number || container || matches!(change, "null" | "text"),
        "acquired" => {
            number_or_bool || matches!(change, "empty list" | "list in place of a map" | "text")
        }
        _ => false,
    };
    wrong_type.then_some("a field of the wrong type")
}

#[test]
fn valid_receipt_edits_still_require_the_recorded_answer() {
    for fixture in ["work.live.status", "work.live.status receipt"] {
        for label in [
            "control",
            "checked_at: null",
            "acquired: null",
            "stored: empty list",
            "identity: text",
            "errors: false",
            "required[0]: text",
            "status: text",
        ] {
            assert_eq!(receipt_reason(fixture, label), None, "{fixture}: {label}");
        }
    }
    assert_eq!(
        receipt_reason("work.live.status", "acquired.chat: text"),
        None
    );
    assert_eq!(
        receipt_reason("work.live.status receipt", "acquired.sample: text"),
        None
    );
}

fn receipt_refusal(home: &Home, path: &Path, label: &str, got: &Observed) -> bool {
    const FILE: &str = "work/feed/direct-cycle.json";
    let Some(reason) = receipt_reason(&home.fixture, label) else {
        return false;
    };
    got.code == Some(2)
        && path == home.data.join(FILE)
        && got.stdout == format!("error: {FILE} holds {reason} (fix: move it away and run careerbrew work feed cycle)\n")
        && matches!(got.events.as_slice(), [event] if event.starts_with(r#"command": "work.live";error": "liveerror";event": "cli.error";"#))
}

fn differs(
    home: &Home,
    argv: &[&str],
    path: &Path,
    damage: &Damage,
    seal: bool,
    label: &str,
) -> Option<(String, String, String)> {
    let want = recorded(&input(home, argv, path, damage, seal), label);
    reset(home);
    apply(home, path, damage, seal);
    let key = key(home);
    let before = tree(home);
    // Observed keeps stdout only. Check the new stderr contract before
    // converting to the legacy comparison shape.
    let mut cmd = std::process::Command::new(env!("CARGO_BIN_EXE_careerbrew-native"));
    cmd.args(argv);
    common::base(&mut cmd, home);
    cmd.current_dir(&home.home)
        .env("CAREERBREW_NATIVE_BIN", common::BIN);
    let output = cmd.output().unwrap();
    let message = String::from_utf8_lossy(&output.stderr);
    // These startup failures must never pass through the general handover exemption.
    if home.fixture == "start" && path == home.data.join("day/calendars.yaml") {
        let expected = match label {
            "a list" => Some((1, "expected a mapping for calendars")),
            "calendars: zero" => Some((1, "calendars must be a list")),
            "calendars[0]: huge number" | "calendars[0]: list in place of a map" => {
                Some((2, "each entry in calendars must be a mapping"))
            }
            "raw not UTF-8" => Some((1, "invalid text in the calendars record")),
            _ => None,
        };
        if let Some((line, wrong)) = expected {
            assert_eq!(output.status.code(), Some(1), "{label}");
            assert!(output.stdout.is_empty(), "{label}");
            assert_eq!(message,format!("error: day/calendars.yaml, line {line}: {wrong} (fix: restore the file from a backup). Nothing was changed.\n"),"{label}");
            assert!(before == tree(home), "{label}");
        }
    }
    let named = output.status.code() == Some(1)
        && output.stdout.is_empty()
        && message.lines().count() == 1
        && path
            .strip_prefix(&home.data)
            .is_ok_and(|rel| message.starts_with(&format!("error: {}, ", rel.display())))
        && (message.contains(", line ") || message.contains(", item "))
        && message.contains(" (fix: ")
        && message.ends_with("). Nothing was changed.\n");
    let sent_refusal = matches!(home.fixture.as_str(), "day.check" | "day.history" | "day.render")
        && path == home.data.join("day/pm-sent-2026-12-02.md")
        && output.status.code() == Some(2)
        && output.stdout.is_empty()
        && message == "Cannot read the previous workday's sent PM update (day/pm-sent-2026-12-02.md). Restore it from a good backup before sending.\n";
    let agents_refusal = matches!(home.fixture.as_str(), "day.pm-grade" | "day.send")
        && path == home.data.join("work/agents/events.jsonl")
        && output.status.code() == Some(1)
        && output.stdout.is_empty()
        && message == "Cannot read work/agents/events.jsonl. Restore it from a good backup.\n";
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
    if unwritten
        && (work_day
            || common::named_refusal(&rust)
            || ((named || sent_refusal || agents_refusal) && quiet)
            || receipt_refusal(home, path, label, &rust))
    {
        return None;
    }
    let (expected, stdout, logs, files): Answer = serde_json::from_value(want.clone()).unwrap();
    let mut what = Vec::new();
    let mut detail = String::new();
    if rust.code == Some(64) {
        what.push(if unwritten {
            "events".to_owned()
        } else {
            format!(
                "wrote[{}]",
                apart(&opened(&key, before), &opened(&key, after))
            )
        });
    } else {
        let (exit, mut out, rows, mut saved) = answer(
            home,
            &rust,
            &key,
            before,
            after,
            matches!(damage, Damage::Nothing),
        );
        if home.fixture == "changes" && saved.contains_key("records/changes/events.jsonl") {
            out = company_pivots(home, &key, &rust, &mut saved);
        }
        if expected != exit || stdout != out {
            what.push("output".into());
        }
        if logs != rows {
            what.push("events".into());
        }
        if files != saved {
            what.push(format!("files[{}]", apart(&files, &saved)));
        }
        if matches!(damage, Damage::Nothing) && !what.is_empty() {
            let actual = (exit, out, rows, saved);
            eprintln!(
                "{} [{label}]: expected {want}; got {actual:?}",
                home.fixture
            );
            detail = format!(" detail={:016x}", fnv(&format!("{want}|{actual:?}")));
        }
    }
    if what.is_empty() {
        return None;
    }
    let status = expected.map_or("signal".into(), |c| c.to_string());
    let outcome = format!(
        "py={status} rust={} {}{detail}",
        code(&rust),
        what.join("+")
    );
    Some((outcome, format!("{status} stdout={stdout}"), short(&rust)))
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
    let control = differs(
        &first,
        &words(&argv),
        &first.data,
        &Damage::Nothing,
        false,
        "control",
    );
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
            let pin = common::pin_here();
            scope.spawn(|| {
                pin();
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
                    let once = || differs(&home, &argv, &path, damage, *seal, label);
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

/// Compare the recorded copies of one file across all nightly shards.
pub fn differences_for_file(home: &Home, case: &Case, file: &str) -> Vec<Difference> {
    let _reopen = Reopen(home);
    let argv = args(home, case);
    let path = home.data.join(file);
    let (text, seal) = source(home, &path);
    // The recorder samples startup inputs by their path relative to the live home.
    let relative = path.strip_prefix(live(home)).unwrap().display().to_string();
    damages(&relative, text.as_deref(), seal)
        .into_iter()
        .filter(|(label, _)| !thinned(case.name, &relative, label))
        .filter_map(|(label, copy)| {
            let (outcome, python, rust) = differs(home, &words(&argv), &path, &copy, seal, &label)?;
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
    let real = differs(home, &argv, &path, &copy, seal, damage);
    let (exit, stdout): (Option<i32>, String) = serde_json::from_value(
        recorded(
            &format!("fault:{}", input(home, &argv, &path, &copy, seal)),
            damage,
        )
        .clone(),
    )
    .unwrap();
    println!(
        "known fault {} {file} [{damage}]: real Rust {}; Python exit {:?}, the double answers exit {:?}",
        case.name,
        real.as_ref().map_or("keeps the rule", |(o, _, _)| o.as_str()),
        exit,
        good.code,
    );
    reset(home);
    let name = format!("{} {file} [{damage}]", case.name);
    // A hand-over or a refusal would differ from Python on every copy.
    if good.code != Some(0) {
        return Some(format!("{name}: the good home does not succeed"));
    }
    ((exit, stdout) == (good.code, digest(home, &good.stdout)))
        .then(|| format!("{name}: {SAME_AS_GOOD}"))
}
