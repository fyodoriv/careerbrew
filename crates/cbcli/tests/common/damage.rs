//! Damaged copies of one input file, run through live Python and Rust (#2073).
//! The rule: Rust hands over (exit 64) or refuses by name with nothing
//! written, or it gives Python's exit code, output and saved files.
use crate::common::{self, Home, Observed, Side};
use careerbrew_vault::{atomic, canon::Canon, json_yaml, synthetic::key_for_data};
use std::collections::BTreeSet;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

/// The top-level keys of one file that are damaged one by one.
const KEYS: usize = 12;

/// Python writes each path it opens to `CAREERBREW_READ_LOG`.
const READ_LOG: &str = r#"import os, sys
_path = os.environ.get("CAREERBREW_READ_LOG")
if _path:
    _log = os.open(_path, os.O_WRONLY | os.O_APPEND | os.O_CREAT, 0o600)

    def _hook(event, args):
        if event == "open" and isinstance(args[0], str):
            os.write(_log, (args[0] + "\n").encode("utf-8", "replace"))

    sys.addaudithook(_hook)
"#;

enum Damage {
    Text(Vec<u8>),
    Folder,
    NoRead,
}

/// One command of the list, with the home it runs in.
pub struct Case {
    pub command: &'static str,
    /// `{home}` stands for the home folder.
    pub args: &'static [&'static str],
}

fn args(home: &Home, case: &Case) -> Vec<String> {
    let folder = home.home.display().to_string();
    case.args
        .iter()
        .map(|word| word.replace("{home}", &folder))
        .collect()
}

fn words(list: &[String]) -> Vec<&str> {
    list.iter().map(String::as_str).collect()
}

/// Every file a command could read, as paths under the folder that holds
/// the data root and the home folder.
fn universe(live: &Path, home: &Home, case: &Case) -> Vec<PathBuf> {
    fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                walk(&path, out);
            } else if path.extension().is_none_or(|e| e != "lock") {
                out.push(path);
            }
        }
    }
    let mut files = Vec::new();
    walk(&home.data, &mut files);
    files.retain(|path| !path.starts_with(home.data.join("logs")));
    // The files the arguments name, outside the data root.
    files.extend(
        args(home, case)
            .iter()
            .map(PathBuf::from)
            .filter(|path| path.is_absolute() && path.is_file()),
    );
    let mut files: Vec<PathBuf> = files
        .iter()
        .map(|path| path.strip_prefix(live).unwrap().to_owned())
        .collect();
    files.sort();
    files
}

/// The files either side reads: those Python opens, and those whose loss
/// changes what Rust answers.
fn read_by(home: &Home, case: &Case) -> Vec<PathBuf> {
    let argv = args(home, case);
    let live = home.home.parent().unwrap().to_owned();
    let folder = tempfile::tempdir().unwrap();
    fs::write(folder.path().join("sitecustomize.py"), READ_LOG).unwrap();
    let log = folder.path().join("opened");
    common::restore(home);
    let all = universe(&live, home, case);
    let python = common::observe_configured(home, &words(&argv), &Side::Python, |cmd| {
        let path = format!("{}:{}", common::model_guard(), folder.path().display());
        cmd.env("PYTHONPATH", path).env("CAREERBREW_READ_LOG", &log);
    });
    assert_eq!(python.code, Some(0), "{}: {python:?}", case.command);
    let opened: BTreeSet<PathBuf> = fs::read_to_string(&log)
        .expect("the read log is empty")
        .lines()
        .filter_map(|line| Path::new(line).strip_prefix(&live).ok())
        .map(Path::to_owned)
        .collect();
    let good = common::observe(home, &words(&argv), &Side::Native);
    assert_eq!(
        (good.code, &good.stdout),
        (python.code, &python.stdout),
        "{}: the good home",
        case.command
    );
    all.into_iter()
        .filter(|rel| {
            if opened.contains(rel) {
                return true;
            }
            common::restore(home);
            apply(&live.join(rel), &Damage::NoRead);
            let got = common::observe_current(home, &words(&argv), &Side::Native);
            (got.code, got.stdout) != (good.code, good.stdout.clone())
        })
        .collect()
}

fn number() -> Canon {
    json_yaml::json_read("7").unwrap()
}

fn text() -> Canon {
    Canon::Str("sample".into())
}

/// Each structural change of one parsed file, by name.
fn shapes(root: &Canon) -> Vec<(String, Canon)> {
    let mut out = Vec::new();
    match root {
        Canon::Map(pairs) => {
            let values = pairs.iter().map(|(_, v)| v.clone()).collect();
            out.push(("list in place of a map".into(), Canon::List(values)));
            for (at, (key, value)) in pairs.iter().enumerate().take(KEYS) {
                let key = match key {
                    Canon::Str(s) | Canon::Date(s) | Canon::DateTime(s) => s.clone(),
                    other => format!("{other:?}"),
                };
                let with = |new: Canon| {
                    let mut pairs = pairs.clone();
                    pairs[at].1 = new;
                    Canon::Map(pairs)
                };
                out.push((format!("{key}: null"), with(Canon::Null)));
                out.push((format!("{key}: number"), with(number())));
                out.push((format!("{key}: text"), with(text())));
                if let Canon::List(items) = value {
                    if !items.is_empty() {
                        let mut items = items.clone();
                        items[0] = text();
                        out.push((format!("{key}[0]: text"), with(Canon::List(items))));
                    }
                }
            }
        }
        Canon::List(items) => {
            let pairs = items
                .iter()
                .enumerate()
                .map(|(at, v)| (Canon::Str(at.to_string()), v.clone()))
                .collect();
            out.push(("map in place of a list".into(), Canon::Map(pairs)));
            if !items.is_empty() {
                let mut items = items.clone();
                items[0] = text();
                out.push(("[0]: text".into(), Canon::List(items)));
            }
        }
        _ => {}
    }
    out
}

/// The damaged copies of a file whose plain text is `plain`.
fn damages(name: &str, plain: &[u8]) -> Vec<(String, Damage)> {
    let mut out: Vec<(String, Damage)> = [
        ("empty", &b""[..]),
        ("not JSON or YAML", b"{]: [\n"),
        ("null", b"null\n"),
        ("a number", b"7\n"),
        ("a text", b"\"sample\"\n"),
        ("not UTF-8", b"\xff\xfe\x00\x81\n"),
    ]
    .into_iter()
    .map(|(label, bytes)| (label.to_owned(), Damage::Text(bytes.to_vec())))
    .collect();
    out.push(("a folder".into(), Damage::Folder));
    out.push(("no read permission".into(), Damage::NoRead));
    let Ok(plain) = std::str::from_utf8(plain) else {
        return out;
    };
    let mut add = |shapes: Vec<(String, Canon)>, write: &dyn Fn(&Canon) -> String| {
        for (label, shape) in shapes {
            out.push((label, Damage::Text(write(&shape).into_bytes())));
        }
    };
    let json = |value: &Canon| json_yaml::json_write(value).unwrap();
    if name.ends_with(".json") {
        if let Ok(root) = json_yaml::json_read(plain) {
            add(shapes(&root), &json);
        }
    } else if name.ends_with(".yaml") || name.ends_with(".yml") {
        if let Ok(root) = json_yaml::yaml_read(plain) {
            add(shapes(&root), &|value| {
                json_yaml::yaml_write(value).unwrap()
            });
        }
    } else if name.ends_with(".jsonl") {
        // The first record stands for every record of the file.
        let (first, rest) = plain.split_once('\n').unwrap_or((plain, ""));
        if let Ok(root) = json_yaml::json_read(first) {
            add(shapes(&root), &|value| {
                format!(
                    "{}\n{rest}",
                    json_yaml::json_line(value).unwrap().trim_end()
                )
            });
        }
    }
    out
}

fn sealed(raw: &[u8]) -> bool {
    raw.starts_with(b"CBV1\n") || raw.starts_with(b"gAAAAA")
}

/// The plain text of a file in the good home, sealed or not.
fn plain(home: &Home, raw: Vec<u8>) -> Vec<u8> {
    if !sealed(&raw) {
        return raw;
    }
    let key = key_for_data(&home.data, Path::new(&home.key), false).unwrap();
    careerbrew_vault::open(Some(&key), &raw).unwrap()
}

/// Puts `damage` at `path`. A text is sealed when the good file is.
fn apply(path: &Path, damage: &Damage) {
    match damage {
        Damage::Text(bytes) => atomic::write_bytes(path, bytes).unwrap(),
        Damage::Folder => {
            fs::remove_file(path).unwrap();
            fs::create_dir(path).unwrap();
        }
        Damage::NoRead => {
            fs::set_permissions(path, fs::Permissions::from_mode(0o000)).unwrap();
        }
    }
}

/// Every data-root file of the home as it is now, before a run.
fn saved(home: &Home) -> Vec<String> {
    let mut files = Vec::new();
    common::walk(&home.data, &home.data, &mut files);
    files.sort();
    files
}

fn short(got: &Observed) -> String {
    let code = got.code.map_or("signal".into(), |c| c.to_string());
    let line: String = got
        .stdout
        .lines()
        .next()
        .unwrap_or_default()
        .chars()
        .take(70)
        .collect();
    format!("{code} {line}").replace('|', "/")
}

/// One damaged copy that the two sides treat differently.
#[derive(Debug)]
pub struct Difference {
    pub command: &'static str,
    pub file: String,
    pub damage: String,
    python: String,
    rust: String,
}

impl Difference {
    pub fn row(&self) -> String {
        format!(
            "| {} | {} | {} | {} | {} |",
            self.command, self.file, self.damage, self.python, self.rust
        )
    }
}

/// Runs one damaged copy on both sides. `None` means they keep the rule.
fn differs(
    home: &Home,
    argv: &[&str],
    path: &Path,
    damage: &Damage,
    seal: bool,
) -> Option<(String, String)> {
    let prepare = || {
        common::restore(home);
        match damage {
            Damage::Text(bytes) if seal => {
                let key = key_for_data(&home.data, Path::new(&home.key), false).unwrap();
                let token = careerbrew_vault::seal(&key, bytes).unwrap();
                apply(path, &Damage::Text(token));
            }
            other => apply(path, other),
        }
    };
    prepare();
    let before = saved(home);
    let rust = common::observe_current(home, argv, &Side::Native);
    let unwritten = rust.files == before;
    if rust.code == Some(64) && rust.stdout.is_empty() && rust.events.is_empty() && unwritten {
        return None;
    }
    if common::named_refusal(&rust) && unwritten {
        return None;
    }
    prepare();
    let python = common::observe_current(home, argv, &Side::Python);
    let output = python.code == rust.code && python.stdout == rust.stdout;
    if output && python.files == rust.files && rust.code != Some(64) {
        return None;
    }
    let note = if rust.code == Some(64) && !unwritten {
        " (wrote files)"
    } else if output {
        " (other files)"
    } else {
        ""
    };
    Some((short(&python), format!("{}{note}", short(&rust))))
}

/// Runs every damaged copy of every file the command reads, on `homes`
/// threads, each with its own home. Returns (cases, differences).
pub fn run(
    case: &Case,
    homes: usize,
    build: &(dyn Fn() -> Home + Sync),
) -> (usize, Vec<Difference>) {
    let first = build();
    let live = first.home.parent().unwrap().to_owned();
    let files = read_by(&first, case);
    assert!(!files.is_empty(), "{}: reads no file", case.command);
    println!("{} reads: {files:?}", case.command);
    common::restore(&first);
    let mut work = Vec::new();
    for rel in &files {
        let raw = fs::read(live.join(rel)).unwrap();
        let seal = sealed(&raw);
        let name = rel.display().to_string();
        for (label, damage) in damages(&name, &plain(&first, raw)) {
            work.push((rel.clone(), label, damage, seal));
        }
    }
    let next = AtomicUsize::new(0);
    let found = Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        for _ in 0..homes {
            scope.spawn(|| {
                let home = build();
                let argv = args(&home, case);
                let argv = words(&argv);
                let live = home.home.parent().unwrap();
                while let Some((rel, label, damage, seal)) =
                    work.get(next.fetch_add(1, Ordering::Relaxed))
                {
                    let path = live.join(rel);
                    let once = || differs(&home, &argv, &path, damage, *seal);
                    // A second look drops a difference of the real clock.
                    if let Some((python, rust)) = once().and_then(|_| once()) {
                        found.lock().unwrap().push(Difference {
                            command: case.command,
                            file: rel.display().to_string(),
                            damage: label.clone(),
                            python,
                            rust,
                        });
                    }
                }
            });
        }
    });
    let mut found = found.into_inner().unwrap();
    found.sort_by(|a, b| (&a.file, &a.damage).cmp(&(&b.file, &b.damage)));
    (work.len(), found)
}
