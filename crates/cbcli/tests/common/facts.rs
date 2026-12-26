//! Fixed facts for the cases that no recording can hold (#2247). A fact is
//! what Python gave for one call: exit code, output, files and events, with
//! each value that changes from run to run masked. No Python runs here.
use crate::common::{self, Home, Observed, Setup, Side};
use serde_json::{json, Value};
use std::{cell::Cell, process::Command};

/// The temporary run that prints what Python gives.
const TAKE: bool = true;
/// The commands each `check` runs.
#[allow(dead_code)]
pub const RUNS: usize = if TAKE { 3 } else { 1 };

thread_local!(static CALL: Cell<usize> = const { Cell::new(0) });

/// Names the folders that differ in each run, and makes a native hand-over fail.
pub fn portable_home(home: &mut Home) {
    home.aliases
        .push((home.home.display().to_string(), "<home>"));
    home.aliases
        .push((home._dir.path().display().to_string(), "<root>"));
    home.aliases
        .push((common::repo().display().to_string(), "<repo>"));
    common::with_env(home, "CAREERBREW_NATIVE_PYTHON", "/nonexistent/python");
}

/// `common::prepare_setup` with the setup commands run by the native binary.
pub fn prepare(setup: &Setup) -> Home {
    let mut home = common::prepare_step(setup, tempfile::tempdir().unwrap(), |home, scenario| {
        for args in scenario.cli {
            run_setup(home, args);
        }
    });
    portable_home(&mut home);
    home
}

/// Runs one setup command with the native binary.
pub fn run_setup(home: &Home, args: &[&str]) {
    let mut cmd = Command::new(common::BIN);
    common::base(&mut cmd, home);
    let done = cmd.args(args).output().unwrap();
    assert!(done.status.success(), "setup {args:?}: {done:?}");
}

/// What a fact holds: a sealed file has no fixed size, and a path in an event
/// or in the output is named.
fn shown(home: &Home, got: &Observed, mask: fn(&mut Observed)) -> Value {
    let mut got = got.clone();
    let name = |text: &str| common::portable(text.to_owned(), &home.aliases);
    for line in &mut got.files {
        let rel = line.split(' ').next().unwrap().to_owned();
        let sealed = std::fs::read(home.data.join(&rel))
            .is_ok_and(|raw| raw.starts_with(b"CBV1\n") || raw.starts_with(b"gAAAAA"));
        if sealed {
            *line = format!("{rel} sealed");
        } else if rel.starts_with("logs/") {
            *line = rel;
        } else if let Ok(text) = std::fs::read_to_string(home.data.join(&rel)) {
            let text = name(&text);
            let masked = steady(&text);
            if masked != text {
                *line = common::file_line(&rel, masked.as_bytes());
            }
        }
    }
    got.stdout = steady(&name(&got.stdout));
    got.events = got.events.iter().map(|row| steady(&name(row))).collect();
    mask(&mut got);
    json!({"code": got.code, "stdout": got.stdout, "files": got.files, "events": got.events})
}

/// The two values that differ between hosted runs: a time from the real clock
/// (every case pins its own day in the past) and the commit of the checkout.
fn steady(text: &str) -> String {
    static HEAD: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    let head = HEAD.get_or_init(|| {
        let out = Command::new("/usr/bin/git")
            .current_dir(common::repo())
            .args(["rev-parse", "HEAD"])
            .output()
            .unwrap();
        String::from_utf8(out.stdout).unwrap().trim().to_owned()
    });
    let today = chrono::Utc::now().format("%Y-%m-%d").to_string();
    let mut parts = text
        .replace(&head[..12], "<commit>")
        .replace(&head[..8], "<commit>")
        .split(&today)
        .map(str::to_owned)
        .collect::<Vec<_>>()
        .into_iter();
    let mut out = parts.next().unwrap_or_default();
    for part in parts {
        let time = |c: char| c.is_ascii_digit() || "T:.+Z-".contains(c);
        out = out + "<written>" + part.trim_start_matches(time);
    }
    out
}

/// Runs the case and compares it with its fact. Returns the native result.
pub fn check_run(
    home: &Home,
    label: &str,
    run: impl Fn(&Side) -> Observed,
    mask: fn(&mut Observed),
) -> Observed {
    let thread = std::thread::current();
    let n = CALL.with(|count| count.replace(count.get() + 1));
    let key = format!(
        "{}::{}#{n}",
        env!("CARGO_CRATE_NAME"),
        thread.name().unwrap()
    );
    if TAKE {
        let first = shown(home, &run(&Side::Python), mask);
        let second = shown(home, &run(&Side::Python), mask);
        let got = run(&Side::Native);
        let native = shown(home, &got, mask);
        println!(
            "FACT {}",
            json!({"key": key, "label": label, "python": first, "again": second, "native": native})
        );
        return got;
    }
    let got = run(&Side::Native);
    let facts: Value = serde_json::from_str(include_str!("facts.json")).unwrap();
    let native = shown(home, &got, mask);
    assert_eq!(facts[&key], native, "{key} ({label}): not the saved fact");
    got
}

/// `check_run` for one plain call.
pub fn check(home: &Home, args: &[&str], label: &str) -> Observed {
    check_run(
        home,
        label,
        |side| common::observe(home, args, side),
        |_| {},
    )
}
