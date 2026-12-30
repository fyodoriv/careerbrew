//! What the gate stories really start (#316). Each story runs once plain and
//! once under Linux `strace`. Every started file of the checkout must be a row
//! of the code inventory, and every start of Python is listed with its story.
//!
//! The output holds counts, story names, program names and paths below the
//! checkout. It never holds file content or a path outside the checkout. A story
//! that fails under the trace also prints the end of its own output, with home
//! and temporary paths hidden.
//!
//! Limits: a script in a copy of the checkout is outside it, and the kernel
//! reads a `#!` line with no system call, so a removed script of that kind
//! shows only by its own name. A file read with `source` or `.` starts no
//! program, so the trace does not see it; the stories read `lib.sh` that way.
//! `calibrate.mjs` and `collect.sh` are no open point: a story's own test
//! programs write them in a temporary folder and run them from there.

use crate::inventory;
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsStr;
use std::fs::File;
use std::io::{BufRead, BufReader, Read};
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Command, ExitCode, Stdio};
use std::time::{Duration, Instant};

/// Relative scripts that a story's own test programs write (see above).
const OWN_FOLDER: [&str; 2] = ["calibrate.mjs", "collect.sh"];

/// One program that started: the `execve` path and its arguments.
#[derive(Debug, PartialEq, Eq)]
pub struct Exec {
    pub path: String,
    pub args: Vec<String>,
}

#[derive(Debug, Default)]
pub struct Report {
    /// Inventory rows that started.
    pub assigned: BTreeSet<String>,
    /// Build outputs and dependencies below the checkout.
    pub built: BTreeSet<String>,
    /// Programs outside the checkout.
    pub external: BTreeSet<String>,
    /// Target to the stories that start it.
    pub unassigned: BTreeMap<String, BTreeSet<String>>,
    /// A relative script argument with no row: its folder is not traced.
    pub unresolved: BTreeMap<String, BTreeSet<String>>,
    /// (story, program) to the number of starts.
    pub python: BTreeMap<(String, String), usize>,
}

/// The top-level comma-separated fields of a call's arguments.
fn fields(text: &str) -> Vec<&str> {
    let (mut found, mut start, mut depth, mut quote) = (Vec::new(), 0, 0i32, false);
    // `-xx` writes every string byte as `\xNN`, so no quote sits inside one.
    for (at, byte) in text.char_indices() {
        match byte {
            '"' => quote = !quote,
            '[' | '{' if !quote => depth += 1,
            ']' | '}' if !quote => depth -= 1,
            ',' if !quote && depth == 0 => {
                found.push(text[start..at].trim());
                start = at + 1;
            }
            _ => {}
        }
    }
    found.push(text[start..].trim());
    found
}

/// A `"\x61\x62"` string; `strace` adds `...` to one it cut.
fn unhex(value: &str) -> Result<String, String> {
    let value = value.strip_suffix("...").unwrap_or(value);
    let inner = value
        .strip_prefix('"')
        .and_then(|value| value.strip_suffix('"'))
        .ok_or("not a quoted string")?;
    let mut parts = inner.split("\\x");
    if parts.next() != Some("") {
        return Err("not a hex string".into());
    }
    let bytes = parts
        .map(|pair| u8::from_str_radix(pair, 16).map_err(|_| "invalid hex".to_owned()))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

/// One complete record. `None` for a start that failed or never returned.
fn call(record: &str) -> Result<Option<Exec>, String> {
    let (name, rest) = record.split_once('(').ok_or("not a call")?;
    // A process that ends before `strace` reads its call has no name, written
    // `???` or `????`. Such a call that succeeded still refuses the trace.
    // `strace` writes `<detached ...>` when it lets go of a process inside a
    // call: that call never reported a result.
    let failed = match rest.rsplit_once(" = ") {
        Some((_, result)) => result.starts_with('?') || result.starts_with("-1 "),
        None => rest.trim() == "<detached ...>",
    };
    if matches!(name, "???" | "????") && failed {
        return Ok(None);
    }
    let skip = match name {
        "execve" => 0,
        "execveat" => 1,
        _ => {
            let name: String = name
                .chars()
                .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '?'))
                .take(40)
                .collect();
            // A record with no name has no arguments: show its shape, so the next
            // form is known. Text in quotes is left out.
            if name.starts_with('?') {
                let shape: Vec<&str> = rest.split('"').step_by(2).collect();
                let shape: String = shape.join("\"\"").chars().take(80).collect();
                return Err(format!("not an exec call: {name}({shape}"));
            }
            return Err(format!("not an exec call: {name}"));
        }
    };
    let (arguments, result) = rest.rsplit_once(" = ").ok_or("no result")?;
    if result != "0" {
        return if result.starts_with("-1 ") || result.starts_with('?') {
            Ok(None)
        } else {
            Err("unknown exec result".into())
        };
    }
    let arguments = arguments.trim_end();
    let arguments = arguments.strip_suffix(')').ok_or("not closed")?;
    let fields = fields(arguments);
    let [path, argv] = [skip, skip + 1].map(|at| fields.get(at).copied());
    let mut path = unhex(path.ok_or("no path")?)?;
    if path.is_empty() {
        path = "<execveat with no pathname>".into();
    }
    let argv = argv.ok_or("no arguments")?;
    let args = match argv.strip_prefix('[').and_then(|v| v.strip_suffix(']')) {
        Some(list) => fields_of(list)?,
        None => Vec::new(),
    };
    Ok(Some(Exec { path, args }))
}

fn fields_of(list: &str) -> Result<Vec<String>, String> {
    fields(list)
        .into_iter()
        .filter(|field| !field.is_empty() && *field != "...")
        .map(unhex)
        .collect()
}

/// Read the combined output of `strace -f -xx -e trace=execve,execveat`.
/// Only successful starts come back. An unknown record refuses the trace.
pub fn parse(trace: &mut dyn BufRead) -> Result<Vec<Exec>, String> {
    let mut pending: BTreeMap<u32, String> = BTreeMap::new();
    let mut execs = Vec::new();
    for line in trace.lines() {
        let line = line.map_err(|_| "cannot read the trace")?;
        let (pid, record) = line.split_once(' ').ok_or("no process id")?;
        let pid: u32 = pid.parse().map_err(|_| "no process id")?;
        let record = record.trim_start();
        if let Some(end) = record.strip_prefix("+++ ") {
            // A thread that execs takes the id of its process.
            if let Some(thread) = end
                .strip_prefix("superseded by execve in pid ")
                .and_then(|end| end.strip_suffix(" +++"))
            {
                let thread: u32 = thread.parse().map_err(|_| "no thread id")?;
                if let Some(start) = pending.remove(&thread) {
                    pending.insert(pid, start);
                }
            } else {
                pending.remove(&pid);
            }
            continue;
        }
        if let Some(start) = record.strip_suffix(" <unfinished ...>") {
            pending.insert(pid, start.to_owned());
            continue;
        }
        let record = match record.strip_prefix("<... ") {
            Some(resumed) => {
                let start = pending.remove(&pid).ok_or("resumed with no start")?;
                let (_, rest) = resumed.split_once(" resumed>").ok_or("bad resume")?;
                start + rest
            }
            None => record.to_owned(),
        };
        execs.extend(call(&record)?);
    }
    if execs.is_empty() {
        return Err("the trace holds no started program".into());
    }
    Ok(execs)
}

fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

fn is_python(name: &str) -> bool {
    name.strip_prefix("python")
        .is_some_and(|rest| rest.bytes().all(|b| b.is_ascii_digit() || b == b'.'))
}

/// Build outputs and installed dependencies: no code of this repository.
fn is_built(relative: &str) -> bool {
    relative
        .split('/')
        .any(|part| matches!(part, "target" | "node_modules" | ".venv"))
}

/// An absolute path with its `.` and `..` parts resolved by name. The
/// checkout holds no linked folder that a `..` could leave another way.
fn normal(path: &str) -> String {
    let mut parts = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            part => parts.push(part),
        }
    }
    format!("/{}", parts.join("/"))
}

/// A relative path as printed: nothing of a folder outside the checkout.
fn shown(path: &str) -> &str {
    if path.starts_with("../../") {
        "outside"
    } else {
        path
    }
}

/// The row a relative path names. The trace does not say from which folder.
fn row_of<'a>(inventory: &'a BTreeSet<String>, mut path: &str) -> Option<&'a String> {
    while let Some(rest) = path.strip_prefix("./").or_else(|| path.strip_prefix("../")) {
        path = rest;
    }
    let tail = format!("/{path}");
    inventory
        .iter()
        .find(|row| *row == path || row.ends_with(&tail))
}

/// The script an interpreter was asked to run, not inline code or a module.
fn script_of(exec: &Exec) -> Option<&str> {
    let name = file_name(&exec.path);
    let shell = matches!(name, "sh" | "bash" | "dash" | "zsh");
    let node = matches!(name, "node" | "nodejs");
    if !(shell || node || is_python(name)) {
        return None;
    }
    let mut args = exec.args.iter().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--" {
            return args.next().map(String::as_str);
        }
        if !arg.starts_with(['-', '+']) {
            return Some(arg);
        }
        let short = !arg.starts_with("--");
        let inline = if shell {
            short && arg.contains(['c', 's'])
        } else {
            matches!(
                arg.as_str(),
                "-c" | "-m" | "-e" | "-p" | "--eval" | "--print"
            )
        };
        if inline || arg == "-" {
            return None;
        }
        // These take the next argument as their value.
        let takes = if shell {
            short && arg.ends_with(['o', 'O']) || arg == "--rcfile"
        } else {
            matches!(
                arg.as_str(),
                "-r" | "--require" | "--import" | "-W" | "--loader"
            ) || node && matches!(arg.as_str(), "--conditions" | "-C")
        };
        if takes {
            args.next();
        }
    }
    None
}

impl Report {
    /// Add one story's starts. `shebang` gives the first line of a script.
    pub fn add(
        &mut self,
        story: &str,
        execs: &[Exec],
        root: &str,
        inventory: &BTreeSet<String>,
        shebang: &dyn Fn(&str) -> Option<String>,
    ) {
        let below = |path: &str| {
            if !path.starts_with('/') {
                return None;
            }
            normal(path)
                .strip_prefix(root)
                .and_then(|rest| rest.strip_prefix('/'))
                .map(str::to_owned)
        };
        for exec in execs {
            let relative = below(&exec.path);
            let python = is_python(file_name(&exec.path))
                || relative
                    .as_deref()
                    .unwrap_or_else(|| exec.path.trim_start_matches("./"))
                    .starts_with(".venv/")
                || shebang(&exec.path).is_some_and(|line| {
                    line.strip_prefix("#!")
                        .is_some_and(|line| line.contains("python"))
                });
            if python {
                let program = relative
                    .clone()
                    .unwrap_or_else(|| file_name(&exec.path).into());
                *self.python.entry((story.into(), program)).or_default() += 1;
            }
            self.target(story, &exec.path, relative, inventory);
            let Some(script) = script_of(exec) else {
                continue;
            };
            if script.starts_with('/') {
                self.target(story, script, below(script), inventory);
                continue;
            }
            let script = script.trim_start_matches("./");
            if let Some(row) = row_of(inventory, script) {
                self.assigned.insert(row.clone());
            } else if !is_built(script) {
                self.unresolved
                    .entry(shown(script).into())
                    .or_default()
                    .insert(story.into());
            }
        }
    }

    /// Whether the run passes: no open point, refused trace or failed story.
    fn clean(&self, refused: usize, failed: usize) -> bool {
        self.unassigned.is_empty() && self.open_scripts() == 0 && refused == 0 && failed == 0
    }

    /// Relative scripts with no row that no story test program writes.
    fn open_scripts(&self) -> usize {
        let scripts = self.unresolved.keys();
        scripts
            .filter(|script| !OWN_FOLDER.contains(&script.as_str()))
            .count()
    }

    fn target(
        &mut self,
        story: &str,
        path: &str,
        relative: Option<String>,
        inventory: &BTreeSet<String>,
    ) {
        if !path.starts_with('/') {
            let path = path.trim_start_matches("./");
            if is_built(path) {
                self.built.insert(path.into());
            } else if let Some(row) = row_of(inventory, path) {
                self.assigned.insert(row.clone());
            } else {
                let by = self.unassigned.entry(shown(path).into()).or_default();
                by.insert(story.into());
            }
            return;
        }
        match relative {
            Some(relative) if is_built(&relative) => {
                self.built.insert(relative);
            }
            Some(relative) if inventory.contains(&relative) => {
                self.assigned.insert(relative);
            }
            Some(relative) => {
                let by = self.unassigned.entry(relative).or_default();
                by.insert(story.into());
            }
            None => {
                self.external.insert(normal(path));
            }
        }
    }
}

/// The story files to run: names, `all`, or `all i/n` for one share.
fn stories(root: &Path, names: &[String]) -> Result<Vec<String>, String> {
    let folder = root.join("tests/e2e");
    let mut all: Vec<String> = std::fs::read_dir(&folder)
        .map_err(|_| "cannot list tests/e2e")?
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
        .filter(|name| name.starts_with("us-"))
        .filter_map(|name| name.strip_suffix(".sh").map(str::to_owned))
        .collect();
    all.sort();
    match names {
        [word] if word == "all" => Ok(all),
        [word, share] if word == "all" => {
            let (at, of) = share
                .split_once('/')
                .and_then(|(at, of)| Some((at.parse::<usize>().ok()?, of.parse().ok()?)))
                .filter(|(at, of): &(usize, usize)| *at >= 1 && at <= of)
                .ok_or("a share is i/n")?;
            Ok(all.into_iter().skip(at - 1).step_by(of).collect())
        }
        // The workflow sends `none` for an empty input.
        [] => Err("name stories, or all".into()),
        [word] if word == "none" => Err("name stories, or all".into()),
        names => match names.iter().find(|name| !all.contains(name)) {
            Some(_) => Err("not a story file of tests/e2e".into()),
            None => Ok(names.to_vec()),
        },
    }
}

/// Run a command from the checkout with all output dropped.
fn quiet(root: &Path, program: &str, args: &[&OsStr]) -> Result<bool, String> {
    logged(root, program, args, Stdio::null(), Stdio::null())
}

/// Run a command from the checkout with its output sent where the caller says.
fn logged(
    root: &Path,
    program: &str,
    args: &[&OsStr],
    out: Stdio,
    errors: Stdio,
) -> Result<bool, String> {
    Command::new(program)
        .args(args)
        .current_dir(root)
        .stdin(Stdio::null())
        .stdout(out)
        .stderr(errors)
        .status()
        .map(|status| status.success())
        .map_err(|_| format!("cannot start {program}"))
}

/// Whether the command passed, and its starts or why the trace is refused.
type Traced = (bool, Result<Vec<Exec>, String>);

/// Run `command` under `strace` and read what it started.
fn traced(root: &Path, out: &Path, command: &[&OsStr]) -> Result<Traced, String> {
    let mut args: Vec<&OsStr> = [
        "-f",
        "--seccomp-bpf",
        "-xx",
        "-s",
        "4096",
        "-e",
        "trace=execve,execveat",
        "-e",
        "signal=none",
        "-o",
    ]
    .map(OsStr::new)
    .to_vec();
    args.push(out.as_os_str());
    args.extend(command);
    let log = File::create(out.with_extension("log")).map_err(|_| "cannot keep the output")?;
    let errors = log.try_clone().map_err(|_| "cannot keep the output")?;
    let passed = logged(root, "strace", &args, log.into(), errors.into())?;
    let file = File::open(out).map_err(|_| "strace wrote no trace")?;
    Ok((passed, parse(&mut BufReader::new(file))))
}

/// The end of a failed story's output, with paths outside the checkout hidden.
fn end_of(output: &str, root: &str) -> Vec<String> {
    let lines: Vec<&str> = output.lines().collect();
    lines[lines.len().saturating_sub(40)..]
        .iter()
        .map(|line| {
            line.replace(root, ".")
                .split(' ')
                .map(|word| match word.find('/') {
                    Some(at) if outside_path(&word[at..]) => "<path>",
                    _ => word,
                })
                .collect::<Vec<_>>()
                .join(" ")
        })
        .collect()
}

fn outside_path(text: &str) -> bool {
    ["/home/", "/tmp/", "/Users/", "/var/"]
        .iter()
        .any(|start| text.starts_with(start))
}

fn first_line(path: &str) -> Option<String> {
    let mut head = [0; 128];
    let read = File::open(path).ok()?.read(&mut head).ok()?;
    let head = String::from_utf8_lossy(&head[..read]);
    head.lines().next().map(str::to_owned)
}

/// The planted control: an unlisted script, started directly and by `bash`.
fn control(root: &Path, text: &str, inventory: &BTreeSet<String>) -> Result<(), String> {
    std::fs::create_dir_all(root.join(".metrics")).map_err(|_| "cannot make .metrics")?;
    let folder = tempfile::tempdir_in(root.join(".metrics")).map_err(|_| "cannot make a folder")?;
    let planted = folder.path().join("planted-unlisted.sh");
    std::fs::write(&planted, "#!/bin/sh\nexit 0\n").map_err(|_| "cannot plant")?;
    std::fs::set_permissions(&planted, std::fs::Permissions::from_mode(0o700))
        .map_err(|_| "cannot plant")?;
    let script = r#""$1" && bash "$1""#;
    let command = ["bash", "-c", script, "_"].map(OsStr::new);
    let mut command = command.to_vec();
    command.push(planted.as_os_str());
    let (passed, execs) = traced(root, &folder.path().join("control.trace"), &command)?;
    let execs = execs?;
    let mut report = Report::default();
    report.add("control", &execs, text, inventory, &first_line);
    let found: Vec<&String> = report.unassigned.keys().collect();
    if passed && found.len() == 1 && found[0].ends_with("/planted-unlisted.sh") {
        println!("story-exec: planted control: 1 unassigned target, reported");
        Ok(())
    } else {
        Err(format!(
            "the planted control found {} targets, not 1",
            found.len()
        ))
    }
}

fn names(set: &BTreeSet<String>) -> String {
    set.iter()
        .map(String::as_str)
        .collect::<Vec<_>>()
        .join(", ")
}

fn run(words: &[String]) -> Result<bool, String> {
    let root = std::env::current_dir()
        .and_then(std::fs::canonicalize)
        .map_err(|_| "cannot read the checkout folder")?;
    let text = root.to_str().ok_or("the checkout path is not UTF-8")?;
    let inventory = inventory::assigned_paths()?;
    let stories = stories(&root, words)?;
    let out = tempfile::tempdir().map_err(|_| "cannot make a folder")?;
    control(&root, text, &inventory)?;

    let mut report = Report::default();
    let (mut plain_failed, mut traced_failed, mut refused) =
        (BTreeSet::new(), BTreeSet::new(), BTreeMap::new());
    let (mut plain_time, mut traced_time) = (Duration::ZERO, Duration::ZERO);
    // A few stories get an untimed first run, so that no timed run builds.
    let warm = stories.len() <= 20;
    for story in &stories {
        let file = format!("tests/e2e/{story}.sh");
        let command = [OsStr::new("bash"), OsStr::new(&file)];
        if warm {
            quiet(&root, "bash", &command[1..])?;
        }
        let start = Instant::now();
        if !quiet(&root, "bash", &command[1..])? {
            plain_failed.insert(story.clone());
        }
        let plain = start.elapsed();
        let start = Instant::now();
        let trace = out.path().join(format!("{story}.trace"));
        let outcome = traced(&root, &trace, &command);
        let with_trace = start.elapsed();
        plain_time += plain;
        traced_time += with_trace;
        println!(
            "story-exec: {story}: {:.1} s plain, {:.1} s traced",
            plain.as_secs_f64(),
            with_trace.as_secs_f64()
        );
        let (passed, execs) = outcome.unwrap_or_else(|reason| (true, Err(reason)));
        if !passed {
            traced_failed.insert(story.clone());
            let output = std::fs::read(trace.with_extension("log")).unwrap_or_default();
            for line in end_of(&String::from_utf8_lossy(&output), text) {
                println!("story-exec: {story} output: {line}");
            }
        }
        match execs {
            Ok(execs) => report.add(story, &execs, text, &inventory, &first_line),
            Err(reason) => {
                refused.insert(story.clone(), reason);
            }
        }
    }

    println!(
        "story-exec: stories observed {}",
        stories.len() - refused.len()
    );
    println!(
        "story-exec: failed plain {} [{}], failed traced {} [{}]",
        plain_failed.len(),
        names(&plain_failed),
        traced_failed.len(),
        names(&traced_failed)
    );
    for (story, reason) in &refused {
        println!("story-exec: trace refused: {story}: {reason}");
    }
    println!(
        "story-exec: targets: assigned {}, build outputs {}, outside {}, unassigned {}, \
         relative scripts with no row {}",
        report.assigned.len(),
        report.built.len(),
        report.external.len(),
        report.unassigned.len(),
        report.open_scripts()
    );
    for (target, by) in &report.unassigned {
        println!("unassigned exec target: {target} (stories: {})", names(by));
    }
    for (script, by) in &report.unresolved {
        println!(
            "relative script with no row: {script} (stories: {})",
            names(by)
        );
    }
    for ((story, program), count) in &report.python {
        println!("python start: {story}: {program} x{count}");
    }
    let python: BTreeSet<&String> = report.python.keys().map(|(story, _)| story).collect();
    println!(
        "story-exec: python starts {} in {} stories",
        report.python.values().sum::<usize>(),
        python.len()
    );
    println!(
        "story-exec: minutes {:.1} plain, {:.1} traced, ratio {:.2}",
        plain_time.as_secs_f64() / 60.0,
        traced_time.as_secs_f64() / 60.0,
        traced_time.as_secs_f64() / plain_time.as_secs_f64().max(0.001)
    );
    let failed = plain_failed.union(&traced_failed).count();
    Ok(report.clean(refused.len(), failed))
}

/// Exit 0: every started file of the checkout has a row and every story passed;
/// 1: an unassigned target, a relative script with no row, a refused trace or a
/// failed story; 2: the run could not be made.
pub fn command(words: &[std::ffi::OsString]) -> ExitCode {
    let words: Vec<String> = words
        .iter()
        .flat_map(|word| {
            word.to_string_lossy()
                .split_whitespace()
                .map(str::to_owned)
                .collect::<Vec<_>>()
        })
        .collect();
    match run(&words) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(reason) => {
            eprintln!("story-exec: {reason}");
            ExitCode::from(2)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(text: &str) -> String {
        let bytes: String = text.bytes().map(|b| format!("\\x{b:02x}")).collect();
        format!("\"{bytes}\"")
    }

    fn call(path: &str, args: &[&str]) -> String {
        let args: Vec<String> = args.iter().map(|arg| hex(arg)).collect();
        format!(
            "execve({}, [{}], 0x7ffd /* 9 vars */",
            hex(path),
            args.join(", ")
        )
    }

    fn line(pid: u32, path: &str, args: &[&str]) -> String {
        format!("{pid}  {}) = 0\n", call(path, args))
    }

    fn read(trace: &str) -> Result<Vec<Exec>, String> {
        parse(&mut trace.as_bytes())
    }

    fn exec(path: &str, args: &[&str]) -> Exec {
        Exec {
            path: path.into(),
            args: args.iter().map(|arg| (*arg).to_owned()).collect(),
        }
    }

    fn report(execs: &[Exec]) -> Report {
        let inventory = ["scripts/check.sh", "tests/e2e/us-01-setup.sh"]
            .into_iter()
            .map(str::to_owned)
            .collect();
        let mut report = Report::default();
        report.add("us-01-setup", execs, "/work", &inventory, &|path| {
            (path == "/usr/bin/tool").then(|| "#!/usr/bin/python3".into())
        });
        report
    }

    fn keys(map: &BTreeMap<String, BTreeSet<String>>) -> Vec<&str> {
        map.keys().map(String::as_str).collect()
    }

    #[test]
    fn successful_starts_are_read_with_their_arguments() {
        let trace = [
            line(10, "/usr/bin/bash", &["bash", "a.sh"]),
            format!("11  {}) = -1 ENOENT (No such file)\n", call("/bin/x", &[])),
            format!("11  {} <unfinished ...>\n", call("/bin/true", &["true"])),
            "12  +++ exited with 0 +++\n".into(),
            "11  <... execve resumed>) = 0\n".into(),
            "11  +++ exited with 0 +++\n".into(),
        ]
        .concat();
        assert_eq!(
            read(&trace).unwrap(),
            [
                exec("/usr/bin/bash", &["bash", "a.sh"]),
                exec("/bin/true", &["true"])
            ]
        );
    }

    #[test]
    fn a_thread_that_execs_takes_the_leader_pid() {
        let trace = [
            format!("11  {} <unfinished ...>\n", call("/bin/true", &[])),
            "10  +++ superseded by execve in pid 11 +++\n".into(),
            "10  <... execve resumed>) = 0\n".into(),
        ]
        .concat();
        assert_eq!(read(&trace).unwrap(), [exec("/bin/true", &[])]);
    }

    #[test]
    fn unknown_records_and_empty_traces_are_refused() {
        for bad in ["", "10  openat(1) = 0\n", "nonsense\n"] {
            assert!(read(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_planted_unlisted_script_is_reported_once() {
        let report = report(&[
            exec("/work/scripts/check.sh", &[]),
            exec("/work/planted.sh", &[]),
            exec("/usr/bin/bash", &["bash", "-eu", "/work/planted.sh"]),
            exec("/usr/bin/bash", &["bash", "-o", "pipefail", "/tmp/x.sh"]),
            exec("/usr/bin/bash", &["bash", "-ec", "/work/not-a-script"]),
            exec("/work/target/debug/careerbrew", &[]),
        ]);
        assert_eq!(keys(&report.unassigned), ["planted.sh"]);
        assert_eq!(report.assigned.len(), 1);
        assert_eq!(report.built.len(), 1);
        assert_eq!(report.external.len(), 2);
        assert!(report.unresolved.is_empty());
    }

    #[test]
    fn relative_script_arguments_resolve_by_name_or_stay_open() {
        let report = report(&[
            exec("/usr/bin/bash", &["bash", "scripts/check.sh"]),
            exec("/usr/bin/bash", &["bash", "e2e/us-01-setup.sh"]),
            exec("/usr/bin/bash", &["bash", "made-up.sh"]),
        ]);
        assert!(report.unassigned.is_empty());
        assert_eq!(keys(&report.unresolved), ["made-up.sh"]);
        assert_eq!(report.assigned.len(), 2);
    }

    #[test]
    fn node_conditions_precede_the_script() {
        // Run 52721075421, with a synthetic second condition and worker path.
        let trace = line(
            42,
            "/usr/bin/node",
            &[
                "node",
                "--conditions",
                "node",
                "--conditions",
                "development",
                "/work/web/node_modules/example/worker.js",
            ],
        );
        let starts = read(&trace).unwrap();
        let report = report(&starts);
        assert!(report.unresolved.is_empty(), "{:?}", report.unresolved);
        assert!(report.built.contains("web/node_modules/example/worker.js"));
        assert!(report.clean(0, 0));
    }

    #[test]
    fn unknown_node_scripts_still_fail() {
        for args in [
            &["node", "--conditions", "node", "unknown.js"][..],
            &["node", "-C", "development", "unknown.js"],
            &["node", "--conditions=node", "unknown.js"],
            &["node", "node"],
        ] {
            let report = report(&[exec("/usr/bin/node", args)]);
            assert_eq!(keys(&report.unresolved), [*args.last().unwrap()]);
            assert!(!report.clean(0, 0));
        }
    }

    #[test]
    fn every_python_start_is_counted_for_its_story() {
        let report = report(&[
            exec("/usr/bin/python3", &["python3", "-c", "1"]),
            exec("/usr/bin/python3", &["python3", "-m", "x"]),
            exec("/work/.venv/bin/careerbrew", &[]),
            exec("/usr/bin/tool", &[]),
            exec("/usr/bin/pythonic-not", &[]),
        ]);
        let starts: Vec<(&str, usize)> = report
            .python
            .iter()
            .map(|((story, program), count)| {
                assert_eq!(story, "us-01-setup");
                (program.as_str(), *count)
            })
            .collect();
        assert_eq!(
            starts,
            [(".venv/bin/careerbrew", 1), ("python3", 2), ("tool", 1)]
        );
    }

    #[test]
    fn a_start_by_a_relative_path_needs_a_row_of_that_name() {
        let report = report(&[
            exec("scripts/check.sh", &[]),
            exec("./scripts/check.sh", &[]),
            exec("target/debug/careerbrew", &[]),
            exec("./made-up.sh", &[]),
        ]);
        assert_eq!(keys(&report.unassigned), ["made-up.sh"]);
        assert_eq!(report.assigned.len(), 1);
        assert_eq!(report.built.len(), 1);
    }

    #[test]
    fn a_path_with_dots_is_mapped_where_it_points() {
        let report = report(&[
            exec("/work/xtask/../target/release/careerbrew", &[]),
            exec("/work/target/../made-up.sh", &[]),
            exec("/usr/bin/bash", &["bash", "../scripts/check.sh"]),
        ]);
        assert_eq!(keys(&report.unassigned), ["made-up.sh"]);
        assert_eq!(report.built.len(), 1);
        assert_eq!(report.assigned.len(), 1);
        assert!(report.unresolved.is_empty());
    }

    #[test]
    fn an_unnamed_call_that_never_returned_is_no_start() {
        let trace = [
            line(10, "/usr/bin/true", &[]),
            "13  ????()                             = ? <unavailable>\n".into(),
            "14  ????()                             = -1 ENOSYS (Function not implemented)\n"
                .into(),
        ]
        .concat();
        assert_eq!(read(&trace).unwrap(), [exec("/usr/bin/true", &[])]);
        assert_eq!(
            read("10  ????() = 0\n").unwrap_err(),
            "not an exec call: ????() = 0"
        );
    }

    #[test]
    fn a_call_that_strace_could_not_name_is_no_start() {
        let trace = [
            line(10, "/usr/bin/true", &[]),
            "13  ????( <unfinished ...>\n".into(),
            "13  <... ???? resumed>) = ?\n".into(),
            "14  ????()                             = ?\n".into(),
        ]
        .concat();
        assert_eq!(read(&trace).unwrap(), [exec("/usr/bin/true", &[])]);
        assert_eq!(
            read("10  openat(1) = 0\n").unwrap_err(),
            "not an exec call: openat"
        );
    }

    // Run 52647992151 refused 12 stories on this name (#3355).
    #[test]
    fn a_call_with_three_marks_is_skipped_only_when_it_did_not_succeed() {
        for name in ["???", "????"] {
            let trace = [
                line(10, "/usr/bin/true", &[]),
                format!("13  {name}()                             = ?\n"),
                format!("14  {name}( <unfinished ...>\n"),
                format!("14  <... {name} resumed>) = -1 ENOSYS (Function not implemented)\n"),
                format!("15  {name}( <detached ...>\n"),
            ]
            .concat();
            assert_eq!(
                read(&trace).unwrap(),
                [exec("/usr/bin/true", &[])],
                "{name}"
            );
            assert_eq!(
                read(&format!("10  {name}() = 0\n")).unwrap_err(),
                format!("not an exec call: {name}() = 0")
            );
        }
        assert!(read("10  execveat(3) x\n").is_err());
        assert!(read("10  execveat( <detached ...>\n").is_err());
    }

    #[test]
    fn a_failed_story_shows_its_last_lines_without_outside_paths() {
        let output = format!("{}FAIL: at /work/a.rs in /tmp/x/y\n", "old\n".repeat(40));
        let shown = end_of(&output, "/work");
        assert_eq!(shown.len(), 40);
        assert_eq!(shown[39], "FAIL: at ./a.rs in <path>");
    }

    #[test]
    fn a_path_that_leaves_the_checkout_prints_as_outside() {
        let report = report(&[
            exec("../../someone/tool.sh", &[]),
            exec("/usr/bin/bash", &["bash", "../../someone/made-up.sh"]),
        ]);
        assert_eq!(keys(&report.unassigned), ["outside"]);
        assert_eq!(keys(&report.unresolved), ["outside"]);
    }

    #[test]
    fn each_open_point_fails_the_run_and_none_passes_it() {
        assert!(Report::default().clean(0, 0));
        assert!(!Report::default().clean(1, 0));
        assert!(!Report::default().clean(0, 1));
        assert!(!report(&[exec("/work/made-up.sh", &[])]).clean(0, 0));
        let relative = |script| report(&[exec("/usr/bin/bash", &["bash", script])]);
        assert!(!relative("made-up.sh").clean(0, 0));
        // Written by a story's own test programs, in their temporary folder.
        assert!(relative("collect.sh").clean(0, 0));
    }

    #[test]
    fn no_story_named_is_refused_in_words() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        for words in [&[][..], &["none".to_owned()][..]] {
            assert_eq!(stories(&root, words).unwrap_err(), "name stories, or all");
        }
    }
}
