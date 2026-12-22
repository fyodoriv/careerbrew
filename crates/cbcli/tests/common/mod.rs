//! The parity harness every native CLI test shares (`parity.rs` and each
//! `step_<module>.rs`): fresh synthetic homes built by each suite, and
//! one observation (stdout, exit code, data-root files, event rows) per side.
#![allow(dead_code)]
use std::path::{Path, PathBuf};
use std::process::Command;

pub const BIN: &str = env!("CARGO_BIN_EXE_careerbrew-native");

pub fn repo() -> PathBuf {
    // The recorder runs today's Rust binary against a frozen Python tree.
    if let Some(root) = std::env::var_os("CAREERBREW_STEP_RECORD_ROOT") {
        return PathBuf::from(root).canonicalize().unwrap();
    }
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

pub fn routes() -> Vec<(String, String)> {
    std::fs::read_to_string(repo().join("config/native-routes.txt"))
        .unwrap()
        .lines()
        .filter(|line| !line.starts_with('#') && !line.trim().is_empty())
        .map(|line| {
            let mut parts = line.split_whitespace();
            let name = parts.next().unwrap().to_owned();
            let route = parts.next().unwrap().to_owned();
            assert!(parts.next().is_none(), "bad route line {line:?}");
            (name, route)
        })
        .collect()
}

/// How a scenario's home is prepared before the command runs: Python CLI
/// argv lists (run with `CAREERBREW_NATIVE=off`) and files to write.
pub struct Scenario {
    pub id: &'static str,
    pub cli: &'static [&'static [&'static str]],
    pub files: &'static [(&'static str, &'static str)],
    /// The routed commands the native binary must serve itself here. Any
    /// other routed command may refuse (exit 64); the console script must
    /// then print Python's result.
    pub serves: &'static [&'static str],
    /// The native binary must refuse every routed command here.
    pub must_refuse: bool,
    /// Set `CAREERBREW_KEY_FILE` with a doubled slash, which Python's
    /// `pathlib` folds when it prints the key path.
    pub odd_key_path: bool,
}

/// One run's observable result.
#[derive(Debug, PartialEq)]
pub struct Observed {
    pub code: Option<i32>,
    pub stdout: String,
    pub files: Vec<String>,
    pub events: Vec<String>,
}

pub enum Side {
    Python,
    Console,
    Native,
}

pub struct Home {
    pub _dir: tempfile::TempDir,
    pub home: PathBuf,
    pub data: PathBuf,
    pub key: String,
    /// `PATH` for every side: `/usr/bin:/bin`, or a fake tools folder first
    /// (`fake_tools`).
    pub path: String,
    /// Temporary values specific to this synthetic home, for portable records.
    pub aliases: Vec<(String, &'static str)>,
    /// Extra environment for every side (`with_env`).
    pub env: Vec<(String, String)>,
}

/// Puts stub tools (`git`, `gh`) first on `PATH` for the Python, console and
/// native runs alike, so a command that shells out sees fixed output on
/// every side. Each body is a `/bin/sh` script; it sees the tool's argv.
pub fn fake_tools(home: &mut Home, tools: &[(&str, &str)]) {
    use std::os::unix::fs::PermissionsExt;
    let bin = home._dir.path().join("fake-bin");
    std::fs::create_dir_all(&bin).unwrap();
    for (name, body) in tools {
        let path = bin.join(name);
        std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    home.path = format!("{}:{}", bin.display(), home.path);
}

/// Sets one extra environment variable for every side.
pub fn with_env(home: &mut Home, key: &str, value: &str) {
    home.env.push((key.to_owned(), value.to_owned()));
}

pub fn base(cmd: &mut Command, home: &Home) {
    cmd.env_clear()
        .current_dir(repo())
        .env("PATH", &home.path)
        .env("HOME", &home.home)
        .env("CAREERBREW_HOME", &home.data)
        .env("CAREERBREW_KEY_FILE", &home.key)
        .env("CAREERBREW_EVENTS", "on")
        .env("DO_NOT_TRACK", "1")
        .env("COLUMNS", "80")
        .env("LINES", "24");
    if let Some(now) = pinned_now() {
        cmd.env("CAREERBREW_NOW", now);
    }
    if let Ok(zone) = std::env::var("CAREERBREW_TEST_ZONE") {
        cmd.env("TZ", zone);
    }
    for (key, value) in &home.env {
        cmd.env(key, value);
    }
    // A step test that needs a PostHog read key value (empty: no key) sets
    // `CAREERBREW_TEST_POSTHOG_PERSONAL_KEY`; both sides then see it.
    if let Ok(key) = std::env::var("CAREERBREW_TEST_POSTHOG_PERSONAL_KEY") {
        cmd.env("CAREERBREW_POSTHOG_PERSONAL_KEY", key);
    }
}

/// Step tests that compare written files pin the clock for both sides with
/// `CAREERBREW_TEST_NOW` (set it before any home is prepared).
pub fn pinned_now() -> Option<String> {
    std::env::var("CAREERBREW_TEST_NOW").ok()
}

/// One data-root file as compared: its path and size, plus a content digest
/// when `CAREERBREW_TEST_CONTENT=1` and the bytes are not a Fernet token
/// (whose IV makes every encryption differ).
pub fn file_line(rel: &str, bytes: &[u8]) -> String {
    let content = std::env::var("CAREERBREW_TEST_CONTENT").as_deref() == Ok("1");
    if !content || bytes.starts_with(b"gAAAAA") || bytes.starts_with(b"CBV1\n") {
        return format!("{rel} {}", bytes.len());
    }
    // FNV-1a 64: a change detector, not a security hash.
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{rel} {} {hash:016x}", bytes.len())
}

/// Turns on content digests and pins the clock for every run in this test
/// binary. Call it first in each test of a step file.
pub fn strict(now: &str) {
    std::env::set_var("CAREERBREW_TEST_CONTENT", "1");
    std::env::set_var("CAREERBREW_TEST_NOW", now);
}

/// A step scenario: Python CLI setup commands and files, then argv forms.
pub struct Setup {
    pub id: &'static str,
    pub cli: &'static [&'static [&'static str]],
    pub files: &'static [(&'static str, &'static str)],
}

/// Builds a home for a step scenario (no refusal rules: `Setup` has none).
pub fn prepare_setup(setup: &Setup) -> Home {
    prepare_step(setup, tempfile::tempdir().unwrap(), python_setup)
}

pub fn prepare_step(
    setup: &Setup,
    dir: tempfile::TempDir,
    init: impl FnOnce(&Home, &Scenario),
) -> Home {
    prepare_with(
        &Scenario {
            id: setup.id,
            cli: setup.cli,
            files: setup.files,
            serves: &[],
            must_refuse: false,
            odd_key_path: false,
        },
        dir,
        init,
    )
}

/// Checks only that the native binary refuses one argv (exit 64, no output,
/// no events). For a case whose Python run writes different bytes on each
/// run, so the console script cannot be compared with a second Python run.
#[allow(dead_code)]
pub fn assert_refused(home: &Home, args: &[&str], label: &str) {
    let direct = observe(home, args, &Side::Native);
    assert_eq!(direct.code, Some(64), "{label}: {args:?} served natively");
    assert!(
        direct.stdout.is_empty() && direct.events.is_empty(),
        "{label}: {args:?}"
    );
}

/// The other homes of a case that `init` wrote: one with a redaction terms
/// list and one encrypted. Native either matches Python or refuses with no
/// output. `sealed` lists only commands that write no encrypted record, whose
/// bytes differ on each run.
#[allow(dead_code)]
pub fn assert_parity_after_init(ids: [&'static str; 2], terms: &[&[&str]], sealed: &[&[&str]]) {
    let homes = [
        (
            ids[0],
            &[
                (".plaintext", ""),
                ("sensitive-terms.txt", "PROJECTZEBRA\n"),
            ][..],
            terms,
        ),
        (ids[1], &[][..], sealed),
    ];
    for (id, files, argvs) in homes {
        let home = prepare_setup(&Setup {
            id,
            cli: &[&["init"]],
            files,
        });
        for args in argvs {
            assert_same(&home, args, false, id);
        }
    }
}

/// Checks that a native refusal leaves the whole file tree as it was. The
/// inbox lock is left out: it is taken before the items are read, as Python
/// does.
#[allow(dead_code)]
pub fn assert_refused_unwritten(home: &Home, args: &[&str], label: &str) {
    restore(home);
    let mut before = Vec::new();
    walk(&home.data, &home.data, &mut before);
    before.sort();
    let direct = observe(home, args, &Side::Native);
    assert_eq!(direct.code, Some(64), "{label}: {args:?} served natively");
    let mut after = direct.files;
    after.retain(|row| !row.starts_with("day/inbox.lock 0 "));
    before.retain(|row| !row.starts_with("day/inbox.lock 0 "));
    assert_eq!(after, before, "{label}: {args:?} wrote");
}

/// Checks one argv in a prepared home: the native binary must serve it
/// (when `must_serve`) and match Python, and the console script with the
/// committed routes must match Python too. Returns true when it served.
pub fn assert_same(home: &Home, args: &[&str], must_serve: bool, label: &str) -> bool {
    compare_live(home, args, must_serve, label).1
}

/// Only the live checks and recorder start Python.
pub fn compare_live(home: &Home, args: &[&str], must_serve: bool, label: &str) -> (Observed, bool) {
    let want = observe(home, args, &Side::Python);
    let direct = observe(home, args, &Side::Native);
    let served = direct.code != Some(64);
    if must_serve {
        assert!(served, "{label}: {args:?} refused natively");
    }
    if served {
        assert_eq!(direct, want, "{label}: {args:?} natively");
    } else {
        assert!(
            direct.stdout.is_empty() && direct.events.is_empty(),
            "{label}: {args:?}"
        );
    }
    let mut console = observe(home, args, &Side::Console);
    if !served {
        if let Some(at) = console
            .events
            .iter()
            .position(|row| row.contains("cli.native_unsupported"))
        {
            console.events.remove(at);
        }
    }
    assert_eq!(console, want, "{label}: {args:?} via the console script");
    (want, served)
}

pub fn python(home: &Home, args: &[&str]) -> Command {
    let mut cmd = Command::new(repo().join(".venv/bin/python"));
    cmd.args(["-m", "careerbrew"]).args(args);
    base(&mut cmd, home);
    cmd
}

/// Builds the scenario's home once under `<dir>/live`, then keeps a copy in
/// `<dir>/snap`: every run restores it to the same paths, so each side sees
/// the same bytes and prints the same paths (a key path, a backup name).
pub fn prepare(scenario: &Scenario) -> Home {
    prepare_with(scenario, tempfile::tempdir().unwrap(), python_setup)
}

pub fn python_setup(home: &Home, scenario: &Scenario) {
    for args in scenario.cli {
        let done = python(home, args)
            .env("CAREERBREW_NATIVE", "off")
            .output()
            .unwrap();
        assert!(
            done.status.success(),
            "{}: setup {args:?}: {done:?}",
            scenario.id
        );
    }
}

fn prepare_with(
    scenario: &Scenario,
    dir: tempfile::TempDir,
    init: impl FnOnce(&Home, &Scenario),
) -> Home {
    let live = dir.path().join("live");
    let sep = if scenario.odd_key_path { "//" } else { "/" };
    let home = Home {
        home: live.join("home"),
        data: live.join("data"),
        key: format!("{}{sep}backup.key", live.join("home").display()),
        path: std::env::var("CAREERBREW_TEST_TOOL_PATH")
            .unwrap_or_else(|_| "/usr/bin:/bin".to_owned()),
        aliases: Vec::new(),
        env: Vec::new(),
        _dir: dir,
    };
    std::fs::create_dir_all(&home.home).unwrap();
    for (name, text) in scenario.files {
        let path = home.data.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    init(&home, scenario);
    let log = home.data.join("logs/events.jsonl");
    let _ = std::fs::remove_file(log);
    let live = home.home.parent().unwrap();
    let snap = live.with_file_name("snap");
    copy_tree(live, &snap);
    home
}

/// `cp -Rp`: keeps the key file's mode, which the vault checks.
pub fn copy_tree(from: &Path, to: &Path) {
    let done = Command::new("/bin/cp")
        .arg("-Rp")
        .arg(from)
        .arg(to)
        .output()
        .unwrap();
    assert!(done.status.success(), "{done:?}");
}

pub fn restore(home: &Home) {
    let live = home.home.parent().unwrap();
    std::fs::remove_dir_all(live).unwrap();
    copy_tree(&live.with_file_name("snap"), live);
}

pub fn walk(root: &Path, dir: &Path, out: &mut Vec<String>) {
    walk_with(root, dir, out, &[]);
}

pub fn portable(mut text: String, aliases: &[(String, &'static str)]) -> String {
    for (value, label) in aliases {
        text = text.replace(value, label);
    }
    text
}

fn walk_with(root: &Path, dir: &Path, out: &mut Vec<String>, aliases: &[(String, &'static str)]) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries {
        let path = entry.unwrap().path();
        if path.is_dir() {
            walk_with(root, &path, out, aliases);
        } else {
            let bytes = std::fs::read(&path).unwrap_or_default();
            let rel = path.strip_prefix(root).unwrap().display().to_string();
            if rel != "logs/events.jsonl" {
                let bytes = if aliases.is_empty() {
                    bytes
                } else {
                    match String::from_utf8(bytes) {
                        Ok(text) => portable(text, aliases).into_bytes(),
                        Err(binary) => binary.into_bytes(),
                    }
                };
                out.push(file_line(&rel, &bytes));
            }
        }
    }
}

/// An event row without its clock fields (`ts`, `ms`).
pub fn normalize(row: &str) -> String {
    let mut out = String::new();
    for part in row
        .trim_end()
        .trim_matches(|c| c == '{' || c == '}')
        .split(", \"")
    {
        let part = part.trim_start_matches('"');
        if part.starts_with("ts\"") || part.starts_with("ms\"") {
            continue;
        }
        out.push_str(part);
        out.push(';');
    }
    out
}

pub fn observe(home: &Home, args: &[&str], side: &Side) -> Observed {
    restore(home);
    observe_current(home, args, side)
}

/// Observe after the caller restores the home and acquires any fixture locks.
pub fn observe_current(home: &Home, args: &[&str], side: &Side) -> Observed {
    let output = match side {
        Side::Python => python(home, args)
            .env("CAREERBREW_NATIVE", "off")
            .output()
            .unwrap(),
        Side::Console => python(home, args)
            .env("CAREERBREW_NATIVE_BIN", BIN)
            .output()
            .unwrap(),
        Side::Native => {
            let mut cmd = Command::new(BIN);
            cmd.args(args);
            base(&mut cmd, home);
            cmd.output().unwrap()
        }
    };
    let mut files = Vec::new();
    walk_with(&home.data, &home.data, &mut files, &home.aliases);
    files.sort();
    let events = std::fs::read_to_string(home.data.join("logs/events.jsonl"))
        .unwrap_or_default()
        .lines()
        .map(normalize)
        .collect();
    Observed {
        code: output.status.code(),
        stdout: portable(String::from_utf8(output.stdout).unwrap(), &home.aliases),
        files,
        events,
    }
}

pub fn argv(name: &str) -> Vec<&str> {
    name.split('.').collect()
}

/// Runs `argv` under a pseudo-terminal and prints what it wrote (with
/// `\r\n` as `\n`); exits with its exit code.
pub const PTY: &str = "import os, pty, sys\npid, fd = pty.fork()\nif pid == 0:\n    os.execv(sys.argv[1], sys.argv[1:])\nout = b''\nwhile True:\n    try:\n        chunk = os.read(fd, 65536)\n    except OSError:\n        break\n    if not chunk:\n        break\n    out += chunk\n_, status = os.waitpid(pid, 0)\nsys.stdout.write(out.decode().replace('\\r\\n', '\\n'))\nsys.exit(os.waitstatus_to_exitcode(status))\n";

/// `observe` with stdout on a terminal.
pub fn observe_tty(h: &Home, args: &[&str], side: &Side) -> Observed {
    restore(h);
    let py = repo().join(".venv/bin/python");
    let mut cmd = std::process::Command::new(&py);
    cmd.arg("-c").arg(PTY);
    match side {
        Side::Python | Side::Console => {
            cmd.arg(&py).args(["-m", "careerbrew"]).args(args);
        }
        Side::Native => {
            cmd.arg(BIN).args(args);
        }
    }
    base(&mut cmd, h);
    match side {
        Side::Python => {
            cmd.env("CAREERBREW_NATIVE", "off");
        }
        Side::Console => {
            cmd.env("CAREERBREW_NATIVE_BIN", BIN);
        }
        Side::Native => {}
    }
    let output = cmd.output().unwrap();
    let mut files = Vec::new();
    walk(&h.data, &h.data, &mut files);
    files.sort();
    let events = std::fs::read_to_string(h.data.join("logs/events.jsonl"))
        .unwrap_or_default()
        .lines()
        .map(normalize)
        .collect();
    Observed {
        code: output.status.code(),
        stdout: String::from_utf8(output.stdout).unwrap(),
        files,
        events,
    }
}

pub fn assert_same_tty(h: &Home, args: &[&str], label: &str) {
    let want = observe_tty(h, args, &Side::Python);
    let direct = observe_tty(h, args, &Side::Native);
    assert_ne!(direct.code, Some(64), "{label}: refused natively");
    assert_eq!(direct, want, "{label}: natively");
    let console = observe_tty(h, args, &Side::Console);
    assert_eq!(console, want, "{label}: via the console script");
}

pub fn assert_refused_tty(h: &Home, args: &[&str], label: &str) {
    let direct = observe_tty(h, args, &Side::Native);
    assert_eq!(direct.code, Some(64), "{label}: served natively");
    // On a terminal, stderr shares the pty, so the hand-over notice is the
    // only line allowed.
    assert!(
        direct
            .stdout
            .lines()
            .all(|line| line.starts_with("native: unsupported"))
            && direct.events.is_empty(),
        "{label}: {direct:?}"
    );
}

/// Checks one argv on a terminal through the console script only: it must
/// print and write what Python does, whether the native binary serves it or
/// hands it back (#697). The hand-back's `cli.native_unsupported` row is the
/// only difference allowed.
pub fn assert_console_tty(h: &Home, args: &[&str], label: &str) {
    let want = observe_tty(h, args, &Side::Python);
    let mut console = observe_tty(h, args, &Side::Console);
    if let Some(at) = console
        .events
        .iter()
        .position(|row| row.contains("cli.native_unsupported"))
    {
        console.events.remove(at);
    }
    assert_eq!(console, want, "{label}: via the console script");
}

/// Hold the readiness scan to one tracked fixture even as the source tree grows.
pub fn synthetic_index(home: &mut Home) {
    let folder = home._dir.path().join("scan");
    let mut init = Command::new("git");
    base(&mut init, home);
    assert!(init
        .args(["init", "--quiet", "--template="])
        .arg(&folder)
        .status()
        .unwrap()
        .success());
    with_env(home, "GIT_DIR", folder.join(".git").to_str().unwrap());
    with_env(home, "GIT_WORK_TREE", repo().to_str().unwrap());
    let mut add = Command::new("git");
    base(&mut add, home);
    assert!(add
        .args(["add", "--", "config/native-routes.txt"])
        .status()
        .unwrap()
        .success());
}
