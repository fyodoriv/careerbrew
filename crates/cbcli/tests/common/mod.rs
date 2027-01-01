// Named exception to clippy.toml: a test checks that a written stamp is strict RFC 3339 (#2095).
#![allow(clippy::disallowed_methods)]
//! The parity harness every native CLI test shares (`parity.rs` and each
//! `step_<module>.rs`): fresh synthetic homes built by each suite, and
//! one observation (stdout, exit code, data-root files, event rows) per side.
#![allow(dead_code)]
use std::path::{Path, PathBuf};
use std::process::Command;

pub const BIN: &str = env!("CARGO_BIN_EXE_careerbrew-native");

/// The signed replay inputs include the ladder's source comment (#3474).
/// Restore that one comment before constructing test plugins and their locks.
/// Every other byte still participates in the original checks.
pub fn recorded_ladder() -> String {
    std::fs::read_to_string(repo().join("knowledge/ladders/generic-swe.yaml"))
        .unwrap()
        .replacen(
            "#     migrat/latency -> impact, review -> collaboration (source: crates/career/src/evidence.rs).",
            "#     migrat/latency -> impact, review -> collaboration (source: src/careerbrew/work/evidence.py).",
            1,
        )
}

pub fn repo() -> PathBuf {
    // The recorder runs today's Rust binary against a frozen Python tree.
    if let Some(root) = std::env::var_os("CAREERBREW_STEP_RECORD_ROOT") {
        return PathBuf::from(root).canonicalize().unwrap();
    }
    assert!(
        std::env::var_os("CAREERBREW_STEP_RECORD").is_none(),
        "recording requires the pinned checkout"
    );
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
#[derive(Clone, Debug, PartialEq)]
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
    pub console_bin: PathBuf,
    /// A test may run day start from a checkout with no upstream.
    pub day_start_bin: PathBuf,
    /// Synthetic inputs before the setup commands change the home.
    pub fixture: String,
    /// Temporary values specific to this synthetic home, for portable records.
    pub aliases: Vec<(String, &'static str)>,
    /// Extra environment for every side (`with_env`).
    pub env: Vec<(String, String)>,
    /// Names of variables that are no input of a recorded case.
    pub unrecorded: Vec<&'static str>,
    /// Generated files outside the data snapshot that a recorded case reads.
    pub oracle_inputs: Vec<PathBuf>,
}

/// Puts stub tools (`git`, `gh`) first on `PATH` for the Python, console and
/// native runs alike, so a command that shells out sees fixed output on
/// every side. Each body is a `/bin/sh` script; it sees the tool's argv.
pub fn fake_tools(home: &mut Home, tools: &[(&str, &str)]) {
    let bin = home._dir.path().join("fake-bin");
    std::fs::create_dir_all(&bin).unwrap();
    let text = home._dir.path().join("fake-tool.txt");
    for (name, body) in tools {
        std::fs::write(&text, format!("#!/bin/sh\n{body}\n")).unwrap();
        // Another process writes the script. A child that a parallel test
        // starts could hold our own write handle, and Linux then refuses to
        // run the script ("Text file busy").
        let done = Command::new("/usr/bin/install")
            .args(["-m", "755"])
            .args([&text, &bin.join(name)])
            .status()
            .unwrap();
        assert!(done.success());
    }
    std::fs::remove_file(&text).unwrap();
    home.path = format!("{}:{}", bin.display(), home.path);
}

/// A test-only switch works only in a marked home (#1577), so `base` marks
/// it. A test of the missing mark sets `UNMARKED` in `home.env` instead.
pub const UNMARKED: &str = "CAREERBREW_TEST_UNMARKED";

fn mark_unless_told(home: &Home) -> &Path {
    if !home.env.iter().any(|(key, _)| key == UNMARKED) {
        careerbrew_vault::test_home::marked(&home.data);
    }
    &home.data
}

/// Mark only this temporary CLI fixture, outside its saved records.
pub fn mark_test_owner(data: &Path) {
    std::fs::write(data.with_file_name(".data.careerbrew-test-owner"), "").unwrap();
}

/// Sets one extra environment variable for every side.
pub fn with_env(home: &mut Home, key: &str, value: &str) {
    home.env.push((key.to_owned(), value.to_owned()));
}

/// The model servers a test declares, as `host:port` with commas. `base`
/// sets it empty: no command a test starts reaches a model (#1382). The
/// native client and the Python guard both read it.
pub const MODEL_SERVERS: &str = "CAREERBREW_MODEL_SERVERS";

const ORACLE_PIN: &str = include_str!("../../../../config/step-oracle-pin.txt");

/// The recorder already owns a pinned checkout. Live comparison tests use
/// its helpers too, without putting a Python module in the working tree.
fn oracle_helpers() -> PathBuf {
    if let Some(root) = std::env::var_os("CAREERBREW_STEP_RECORD_ROOT") {
        return PathBuf::from(root).canonicalize().unwrap();
    }
    static HELPERS: std::sync::OnceLock<tempfile::TempDir> = std::sync::OnceLock::new();
    HELPERS
        .get_or_init(|| {
            let temp = tempfile::tempdir().unwrap();
            for file in [
                "tests/__init__.py",
                "tests/oracles/legacy_archive.py",
                "tests/oracles/model_guard/sitecustomize.py",
            ] {
                let output = Command::new("git")
                    .current_dir(repo())
                    .args(["show", &format!("{}:{file}", ORACLE_PIN.trim())])
                    .output()
                    .unwrap();
                assert!(
                    output.status.success(),
                    "missing pinned oracle helper {file}"
                );
                let path = temp.path().join(file);
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                std::fs::write(path, output.stdout).unwrap();
            }
            temp
        })
        .path()
        .to_owned()
}

/// During replay there is no interpreter, so the guard needs no checkout.
pub fn model_guard() -> String {
    if !repo().join(".venv/bin/python").is_file()
        && std::env::var_os("CAREERBREW_STEP_RECORD_ROOT").is_none()
    {
        return "/nonexistent/model-guard".to_owned();
    }
    let guard = oracle_helpers().join("tests/oracles/model_guard");
    assert!(
        guard.join("sitecustomize.py").is_file(),
        "missing pinned model guard"
    );
    guard.to_str().unwrap().to_owned()
}

pub fn base(cmd: &mut Command, home: &Home) {
    cmd.env_clear()
        .current_dir(repo())
        .env("PATH", &home.path)
        .env("HOME", &home.home)
        .env("CAREERBREW_HOME", mark_unless_told(home))
        .env("CAREERBREW_KEY_FILE", &home.key)
        .env("CAREERBREW_EVENTS", "on")
        .env("DO_NOT_TRACK", "1")
        .env("COLUMNS", "80")
        .env("LINES", "24")
        .env(MODEL_SERVERS, "")
        .env("PYTHONPATH", model_guard());
    if let Some(now) = pinned_now() {
        cmd.env("CAREERBREW_NOW", now);
    }
    if let Ok(zone) = std::env::var("CAREERBREW_TEST_ZONE") {
        cmd.env("TZ", zone);
    }
    for (key, value) in &home.env {
        if key == "PYTHONPATH" {
            cmd.env(key, format!("{}:{value}", model_guard()));
        } else {
            cmd.env(key, value);
        }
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
    TEST_NOW
        .with_borrow(Clone::clone)
        .or_else(|| std::env::var("CAREERBREW_TEST_NOW").ok())
}

thread_local! {
    /// The clock of this test. `cargo test` runs the tests of one file in one
    /// process, so another test may change `CAREERBREW_TEST_NOW` at any time.
    static TEST_NOW: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
    /// Content digests for this test only (`strict`).
    static TEST_CONTENT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Intentional difference: a saved work day without the schema version, the
/// write time (#1) and the last finished result of a rerun (#3131), which the
/// recorded Python files do not have. `step_work_day_view` tests that result.
pub fn before_schema(text: &str) -> String {
    if std::env::var_os("CAREERBREW_STEP_RECORD").is_some() {
        return text.to_owned();
    }
    static STAMPED: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(
            r#",\n  "(?:version": \d+|updated_at": "[^"]*"|last_finished": \{\n(?:    .*\n)+  \})"#,
        )
        .unwrap()
    });
    STAMPED.replace_all(text, "").into_owned()
}

/// #816: compare the recorded bytes after undoing only the inferred
/// gap names in these synthetic plans. Explicit tags already had names.
pub fn before_816(rel: &str, text: &str) -> String {
    if std::env::var_os("CAREERBREW_STEP_RECORD").is_some() {
        return text.to_owned();
    }
    let report = rel.starts_with("out/reports/day-plan-")
        || matches!(rel, "out/reports/latest.html" | "out/reports/latest.json");
    // A grouped Cargo target contains several independent file suites.
    let suite = module_path!().rsplit("::").nth(1).unwrap();
    if suite == "step_day_plan_tasks" && report {
        return text
            .replace("closes promotion gap quality;", "closes promotion gap ;")
            .replace(
                "closes promotion gap collaboration;",
                "closes promotion gap ;",
            );
    }
    if suite == "step_rust29f_used" && report {
        return text.replace("closes promotion gap delivery;", "closes promotion gap ;");
    }
    // #816: every task in this suite is untagged.
    if suite == "step_handover_2171" && report {
        return text.replace("closes promotion gap delivery;", "closes promotion gap ;");
    }
    let mut original = text.to_owned();
    if !rel.starts_with("day/plan-") || !text.contains("closes promotion gap ") {
        return original;
    }
    let Ok(plan) = serde_json::from_str::<serde_json::Value>(text) else {
        return original;
    };
    for row in plan["schedule"].as_array().into_iter().flatten() {
        let Some(title) = row["title"].as_str() else {
            continue;
        };
        // The same title can be tagged in another suite. Only these
        // fixture pairs produced an empty name in the Python answer.
        let gap = match (suite, title) {
            ("step_day_plan_tasks", "Synthetic refactor" | "Synthetic refactor in café")
            | ("step_rust28c", "Synthetic refactor")
            | ("step_rust28l", "Small synthetic fix")
            | ("step_web_accept_titles", "fix PROJ-123 login timeout")
            | ("rows_2088_component_answers", "beta fix")
            | ("step_map_day_log", "Fix the flaky checkout test")
            | ("step_handover_2171", "Fix the synthetic alert") => "quality",
            (
                "step_day_plan_tasks",
                "Synthetic\nzeta review" | "Synthetic zeta review" | "Synthetic review",
            )
            | ("rust16_live" | "step_rust16" | "step_rust30", "Add vector search to the docs")
            | (
                "step_rust28c_calendar" | "step_rust28c_focus" | "step_focus_terminal",
                "Review the synthetic change",
            )
            | (
                "step_rust28c" | "step_rust28l" | "step_rust29g" | "step_rust29g_live",
                "Review the synthetic teammate's change",
            )
            | ("step_web_goals", "Review PROJECTZEBRA") => "collaboration",
            ("step_rust28c", "Synthetic design")
            | ("step_map_day_log", "Write the queue design doc")
            | ("step_focus_terminal", "Write a design doc for the synthetic café cache")
            | (
                "step_rust28c"
                | "step_rust28c_calendar"
                | "step_rust28c_focus"
                | "step_rust28c_gates"
                | "step_rust28c_study"
                | "step_rust28h"
                | "step_rust28l",
                "Write a design doc for the synthetic cache",
            ) => "design",
            (
                "step_rust28c"
                | "step_rust28c_calendar"
                | "step_rust28c_focus"
                | "step_rust28l"
                | "step_focus_terminal",
                "Migrate the synthetic queue",
            ) => "impact",
            ("step_rust28c" | "step_rust28h", "Mentor a synthetic teammate on code review") => {
                "leadership,collaboration"
            }
            ("step_rust28c", "Mentor a synthetic newcomer") => "leadership",
            (
                "step_day_rows"
                | "step_rust28c_calendar"
                | "step_rust28c_focus"
                | "step_rust28c_gates"
                | "step_rust28c_study"
                | "step_rust28h",
                "Ship the synthetic billing export",
            )
            | (
                "step_rust29f_changes" | "step_rust29f_used" | "step_start_terms",
                "Ship the parser cleanup",
            )
            | ("step_replan", "Ship the synthetic feature")
            | ("step_rust25" | "step_focus_terminal", "Ship the synthetic export")
            | ("step_start_day_records" | "step_start_terms", "Ship the sample export")
            | ("step_handover_2171", "Ship the synthetic summary" | "Ship the synthetic note")
            | ("step_focus_terminal", "Ship zorble\nquix")
            | ("step_web_accept_titles", "ship the new page 🚀")
            | ("step_web_goals", "Ship the Quibblefrost design") => "delivery",
            ("step_rust29f_used", t) if t.starts_with("Ship  the Globexum parser") => "delivery",
            ("step_handover_2171", t) if t.starts_with("Ship the synthetic report") => "delivery",
            _ => continue,
        };
        if let Some(reason) = row["reason"].as_str() {
            let named = format!("closes promotion gap {gap};");
            let blank = reason.replace(&named, "closes promotion gap ;");
            if blank == reason {
                continue;
            }
            if original.contains(reason) {
                original = original.replacen(reason, &blank, 1);
            } else if let Some(at) = reason.find(&named) {
                // #816: JSON escapes a quote or non-ASCII text after the gap.
                let head = &reason[..at + named.len()];
                let undone = head.replace(&named, "closes promotion gap ;");
                original = original.replacen(head, &undone, 1);
            }
        }
    }
    original
}

/// Intentional difference (#3273). step_rust18 checks both new counts.
/// Compare every other byte with the recorded Python Standup pages.
pub fn before_proof_count(text: &str) -> String {
    text.replacen(
        "<p class=\"note\">1 row failed the proof check. Check the evidence before sharing.</p>\n",
        "",
        1,
    )
    .replacen(
        "<p class=\"note\">4 rows failed the proof check. Check the evidence before sharing.</p>\n",
        "",
        1,
    )
}

pub const PUBLICATION_LOCKS: [&str; 6] = [
    careerbrew_vault::lock::MODE_LOCK,
    "work/feed/.events.jsonl.lock",
    "work/agents/.events.jsonl.lock",
    // #3298: `cards publish` and a report on an explanation take turns.
    "tutor/.explanations.lock",
    // #3297: a collect reads and saves the source totals under it.
    "work/.collect-counts.json.lock",
    // #3298: a watcher turn saves a source check under it.
    "day/.cursors.json.lock",
];

/// Intentional difference (#784): moving advice into three loop notes changed
/// their company hashes. Restore only those pairs in pretty or compact snapshots.
/// The damaged-input suite may replace the company map with a list of its hashes.
pub fn before_784_snapshot(text: &str) -> String {
    let mut snapshot = text.to_owned();
    for (company, current, recorded) in [
        ("amazon", "6b7cbcf2350a352b", "88787f2f67503903"),
        ("gitlab", "150c5a36c190a9c4", "dd67648908ced173"),
        ("google", "e79b7b5e39971405", "eec0d86c7b86aeac"),
    ] {
        for space in ["", " "] {
            let pair = |hash: &str| format!(r#""{company}":{space}"{hash}""#);
            snapshot = snapshot.replace(&pair(current), &pair(recorded));
            let list = format!(r#""companies":{space}["#);
            if let Some(start) = snapshot.find(&list).map(|at| at + list.len()) {
                if let Some(length) = snapshot[start..].find(']') {
                    let end = start + length;
                    let restored = snapshot[start..end]
                        .replace(&format!(r#""{current}""#), &format!(r#""{recorded}""#));
                    snapshot.replace_range(start..end, &restored);
                }
            }
        }
    }
    snapshot
}

/// One data-root file as compared: its path and size, plus a content digest
/// after `strict`, when the bytes are not a Fernet token
/// (whose IV makes every encryption differ).
pub fn file_line(rel: &str, bytes: &[u8]) -> String {
    let original;
    // An intentional difference (issue #5): each evidence line of a native
    // promotion document ends with its claim label. Python wrote none.
    let unlabelled;
    let bytes = match std::str::from_utf8(bytes) {
        Ok(text) if rel == "changes/snapshot.json" => {
            unlabelled = before_784_snapshot(text);
            unlabelled.as_bytes()
        }
        Ok(text) if rel == "out/standup.html" => {
            unlabelled = before_proof_count(text);
            unlabelled.as_bytes()
        }
        Ok(text) if text.starts_with("# Promotion case:") => {
            unlabelled = text.replace(" [self-reported]\n", "\n");
            unlabelled.as_bytes()
        }
        _ => bytes,
    };
    let work = rel.contains("day/work-2");
    let bytes = if let Some(text) = std::str::from_utf8(bytes)
        .ok()
        .filter(|s| work || s.contains("closes promotion gap "))
    {
        original = if work {
            before_schema(text)
        } else {
            before_816(rel, text)
        };
        original.as_bytes()
    } else {
        bytes
    };
    let content = TEST_CONTENT.get();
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

/// Turns on content digests and pins the clock for the runs of the calling
/// thread. Call it first in each test of a step file. It sets no process-wide
/// variable, so no other test in the binary sees either one (#2097). A thread
/// that the test starts takes them with `pin_here`.
pub fn strict(now: &str) {
    TEST_CONTENT.set(true);
    TEST_NOW.set(Some(now.to_owned()));
}

/// The older name of `strict`.
pub fn strict_here(now: &str) {
    strict(now);
}

/// This thread's pins, for a thread that starts commands.
pub fn pin_here() -> impl FnOnce() + Send {
    let content = TEST_CONTENT.get();
    let now = TEST_NOW.with_borrow(Clone::clone);
    move || {
        TEST_CONTENT.set(content);
        TEST_NOW.set(now);
    }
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

/// True when native stopped a damaged or hand-made saved input itself, with
/// the one sentence that says what to do.
#[allow(dead_code)]
pub fn named_refusal(got: &Observed) -> bool {
    got.code.is_some_and(|code| code != 0 && code != 64)
        && [
            "from a good backup",
            "was edited by hand",
            "another account's home folder",
            "careerbrew data edit work/tasks.yaml",
            "cannot be read, so",
            "has an invalid manifest, so nothing ran",
        ]
        .iter()
        .any(|said| got.stdout.contains(said))
}

/// Checks only that the native binary refuses one argv (exit 64, no output,
/// no events). For a case whose Python run writes different bytes on each
/// run, so the console script cannot be compared with a second Python run.
#[allow(dead_code)]
pub fn assert_refused(home: &Home, args: &[&str], label: &str) {
    let direct = observe(home, args, &Side::Native);
    if named_refusal(&direct) {
        return;
    }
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
    assert_parity_after_init_with(prepare_setup, assert_same, ids, terms, sealed);
}

/// `assert_parity_after_init` for a suite with its own setup and comparison,
/// such as the recorded ones.
#[allow(dead_code)]
pub fn assert_parity_after_init_with(
    prepare: fn(&Setup) -> Home,
    same: fn(&Home, &[&str], bool, &str) -> bool,
    ids: [&'static str; 2],
    terms: &[&[&str]],
    sealed: &[&[&str]],
) {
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
        let home = prepare(&Setup {
            id,
            cli: &[&["init"]],
            files,
        });
        for args in argvs {
            same(&home, args, false, id);
        }
    }
}

/// Checks that a native refusal leaves the whole tree, folders included, and
/// the event log as they were. The inbox lock is left out: it is taken before
/// the items are read, as Python does.
#[allow(dead_code)]
pub fn assert_refused_unwritten(home: &Home, args: &[&str], label: &str) {
    assert_unwritten(home, args, 64, label);
}

/// The native binary answers `args` with `code` and writes nothing.
#[allow(dead_code)]
pub fn assert_ended_unwritten(home: &Home, args: &[&str], code: i32, label: &str) {
    assert_unwritten(home, args, code, label);
}

/// The native binary answers `args` with exit 2 and writes nothing.
#[allow(dead_code)]
pub fn assert_stopped_unwritten(home: &Home, args: &[&str], label: &str) {
    assert_unwritten(home, args, 2, label);
}

/// Python fails on `args`. The native binary stops with `code` and a line that
/// names `rel`. Both leave the same data files; each logs its own events.
/// `day end` writes its handoff and work records before it fails in Python;
/// the native stop comes before them.
#[allow(dead_code)]
pub fn assert_stopped_on_a_file(home: &Home, args: &[&str], code: i32, rel: &str, label: &str) {
    let python = observe(home, args, &Side::Python);
    assert_stopped_like(home, args, code, rel, label, python);
}

/// `assert_stopped_on_a_file` against what Python did, live or recorded.
#[allow(dead_code)]
pub fn assert_stopped_like(
    home: &Home,
    args: &[&str],
    code: i32,
    rel: &str,
    label: &str,
    python: Observed,
) {
    let ending = args == ["day", "end"];
    let data = |mut rows: Vec<String>| {
        rows.retain(|row| !row.starts_with("logs/") && !row.contains(".lock "));
        rows.retain(|row| {
            !ending || !(row.starts_with("day/handoff-") || row.starts_with("day/work-"))
        });
        rows.sort();
        rows
    };
    assert_ne!(python.code, Some(0), "{label}: {args:?}: Python reads it");
    let direct = observe(home, args, &Side::Native);
    assert_eq!(direct.code, Some(code), "{label}: {args:?}");
    // `day log` words a damaged note file as its own check did before.
    let log_of_notes = args == ["day", "log"] && rel == "work/evidence.jsonl";
    assert!(
        direct.stdout.contains(&format!("cannot read {rel};"))
            || log_of_notes && direct.stdout.contains("cannot read the evidence log;"),
        "{label}: {args:?}: {}",
        direct.stdout
    );
    assert_eq!(
        data(direct.files),
        data(python.files),
        "{label}: {args:?} wrote"
    );
}

#[allow(dead_code)]
fn assert_unwritten(home: &Home, args: &[&str], code: i32, label: &str) {
    fn folders(root: &Path, dir: &Path, out: &mut Vec<String>) {
        for entry in std::fs::read_dir(dir).into_iter().flatten() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                out.push(format!("{}/", path.strip_prefix(root).unwrap().display()));
                folders(root, &path, out);
            }
        }
    }
    let tree = || {
        let mut rows = Vec::new();
        walk(&home.data, &home.data, &mut rows);
        folders(&home.data, &home.data, &mut rows);
        rows.retain(|row| !row.starts_with("day/inbox.lock 0 "));
        rows.sort();
        let events = std::fs::read_to_string(home.data.join("logs/events.jsonl"))
            .unwrap_or_default()
            .lines()
            .count();
        (rows, events)
    };
    restore(home);
    let before = tree();
    let direct = observe(home, args, &Side::Native);
    if code == 64 && named_refusal(&direct) {
        // The refusal logs its own error event and writes nothing else.
        let data = |rows: Vec<String>| {
            rows.into_iter()
                .filter(|row| !row.starts_with("logs/"))
                .collect::<Vec<_>>()
        };
        assert_eq!(data(tree().0), data(before.0), "{label}: {args:?} wrote");
        return;
    }
    assert_eq!(direct.code, Some(code), "{label}: {args:?}");
    assert_eq!(tree(), before, "{label}: {args:?} wrote");
}

/// Checks one argv in a prepared home: the native binary must serve it
/// (when `must_serve`) and match Python, and the console script with the
/// committed routes must match Python too. Returns true when it served.
pub fn assert_same(home: &Home, args: &[&str], must_serve: bool, label: &str) -> bool {
    compare_live(home, args, must_serve, label).1
}

/// Runs `observe` until one round starts and ends in the same minute, three
/// rounds at most, and returns the last one. Some answers print the minute a
/// file was saved, from the real clock, so runs from two minutes differ. A
/// round that agrees is kept at once, and a real difference stays.
pub fn within_one_minute<T>(
    minute: impl Fn() -> u64,
    agrees: impl Fn(&T) -> bool,
    mut observe: impl FnMut() -> T,
) -> T {
    let mut round = 1;
    loop {
        let before = minute();
        let seen = observe();
        if agrees(&seen) || minute() == before || round == 3 {
            return seen;
        }
        round += 1;
    }
}

/// The console script logs one row when it hands a refusal to Python.
fn drop_refusal_event(console: &mut Observed) {
    let refusal = |row: &String| row.contains("cli.native_unsupported");
    if let Some(at) = console.events.iter().position(refusal) {
        console.events.remove(at);
    }
}

/// `compare_live` passes on this round: `(Python, native, console)`. A quiet
/// refusal agrees, so a test that counts requests sees no second round.
pub fn round_agrees((want, direct, console): &(Observed, Observed, Observed)) -> bool {
    let refused = direct.code == Some(64) && direct.stdout.is_empty() && direct.events.is_empty();
    console == want && (refused || direct == want)
}

/// #809: Rust says how many mail accounts were read, and names a scan that
/// read none first. Python counted the configured accounts, so an expected
/// Python answer is adjusted here. The recorded answers stay as they are.
pub fn mail_summary(text: &str) -> String {
    let Some((head, tail)) = text.split_once(" account(s) in ") else {
        return text.to_owned();
    };
    let Some((start, all)) = head.rsplit_once(" from ") else {
        return text.to_owned();
    };
    let all: usize = match all.parse() {
        Ok(all) if all > 0 && start.contains("mail: ") => all,
        _ => return text.to_owned(),
    };
    let read = all - text.matches("account error ").count();
    let failed = if read == 0 {
        "mail scan FAILED: no account was read, so this is not an empty inbox\n"
    } else {
        ""
    };
    let start = start.replacen("mail: ", &format!("{failed}mail: "), 1);
    format!("{start} from {read} of {all} account(s) in {tail}")
}

fn with_mail_counts(mut observed: Observed) -> Observed {
    observed.stdout = mail_summary(&observed.stdout);
    observed
}

/// Only the live checks and recorder start Python.
pub fn compare_live(home: &Home, args: &[&str], must_serve: bool, label: &str) -> (Observed, bool) {
    let minute = || {
        let now = std::time::SystemTime::now();
        now.duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() / 60
    };
    let (want, direct, console) = within_one_minute(minute, round_agrees, || {
        let want = with_mail_counts(observe(home, args, &Side::Python));
        let direct = observe(home, args, &Side::Native);
        let mut console = observe(home, args, &Side::Console);
        if direct.code == Some(64) {
            drop_refusal_event(&mut console);
            console = with_mail_counts(console);
        }
        (want, direct, console)
    });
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
    assert_eq!(console, want, "{label}: {args:?} via the console script");
    (want, served)
}

pub fn python(home: &Home, args: &[&str]) -> Command {
    let mut cmd = Command::new(repo().join(".venv/bin/python"));
    cmd.args(["-m", "careerbrew"]).args(args);
    base(&mut cmd, home);
    if args.first() == Some(&"backup") {
        cmd.env("CAREERBREW_NATIVE_BIN", BIN);
    }
    cmd
}

/// Builds the scenario's home once under `<dir>/live`, then keeps a copy in
/// `<dir>/snap`: every run restores it to the same paths, so each side sees
/// the same bytes and prints the same paths (a key path, a backup name).
pub fn prepare(scenario: &Scenario) -> Home {
    prepare_with(scenario, tempfile::tempdir().unwrap(), python_setup)
}

/// Keep the interpreter, startup guard and import directory together.
pub fn setup_python(home: &Home) -> Command {
    let mut child = Command::new(repo().join(".venv/bin/python"));
    base(&mut child, home);
    child
}

pub fn legacy_archive(home: &Home) -> Command {
    let mut child = setup_python(home);
    let search = std::env::join_paths([PathBuf::from(model_guard()), oracle_helpers()]).unwrap();
    // -P makes the pinned package win over tests in the current directory.
    child.env("PYTHONPATH", search);
    child.args([
        "-P",
        "-c",
        "from tests.oracles.legacy_archive import create; print(create()[0])",
    ]);
    child
}

pub fn python_setup(home: &Home, scenario: &Scenario) {
    for args in scenario.cli {
        let mut child = if *args == ["backup", "create"] {
            legacy_archive(home)
        } else {
            python(home, args)
        };
        let done = child.env("CAREERBREW_NATIVE", "off").output().unwrap();
        assert!(
            done.status.success(),
            "{}: setup {args:?}: {done:?}",
            scenario.id
        );
    }
}

/// A new folder with a real path when `dir` is behind a link. A Mac reaches its
/// temp folder through `/var`, and a data folder behind a link is Python work.
fn resolved(dir: tempfile::TempDir) -> tempfile::TempDir {
    let real = dir.path().canonicalize().unwrap();
    if real == dir.path() {
        return dir;
    }
    assert!(
        std::fs::read_dir(&real).unwrap().next().is_none(),
        "the folder of a test home must be empty"
    );
    tempfile::tempdir_in(real.parent().unwrap()).unwrap()
}

fn prepare_with(
    scenario: &Scenario,
    dir: tempfile::TempDir,
    init: impl FnOnce(&Home, &Scenario),
) -> Home {
    let dir = resolved(dir);
    let live = dir.path().join("live");
    let sep = if scenario.odd_key_path { "//" } else { "/" };
    let home = Home {
        home: live.join("home"),
        data: live.join("data"),
        key: format!("{}{sep}backup.key", live.join("home").display()),
        path: std::env::var("CAREERBREW_TEST_TOOL_PATH")
            .unwrap_or_else(|_| "/usr/bin:/bin".to_owned()),
        console_bin: BIN.into(),
        day_start_bin: BIN.into(),
        fixture: serde_json::to_string(&(scenario.id, scenario.files, scenario.cli)).unwrap(),
        aliases: Vec::new(),
        env: Vec::new(),
        unrecorded: Vec::new(),
        oracle_inputs: Vec::new(),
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

/// Saves the home as it is now, so that `restore` brings back what the caller
/// added after `prepare_setup`. Without it each run starts from the old copy.
#[allow(dead_code)]
pub fn keep(home: &Home) {
    let live = home.home.parent().unwrap();
    let snap = live.with_file_name("snap");
    std::fs::remove_dir_all(&snap).unwrap();
    copy_tree(live, &snap);
}

pub fn restore(home: &Home) {
    let live = home.home.parent().unwrap();
    let mark = home.data.file_name().map(|name| {
        let name = name.to_string_lossy();
        home.data
            .with_file_name(format!(".{name}.careerbrew-test-owner"))
    });
    let marked = mark.is_some_and(|mark| mark.is_file());
    std::fs::remove_dir_all(live).unwrap();
    copy_tree(&live.with_file_name("snap"), live);
    // The snapshot can be older than the mark (#1577).
    if marked {
        careerbrew_vault::test_home::marked(&home.data);
    }
}

#[allow(dead_code)]
pub fn data_tree(path: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut rows = Vec::new();
    for entry in std::fs::read_dir(path).unwrap() {
        let p = entry.unwrap().path();
        let bytes = if p.is_symlink() {
            std::fs::read_link(&p)
                .unwrap()
                .as_os_str()
                .as_encoded_bytes()
                .to_vec()
        } else if p.is_dir() {
            rows.extend(data_tree(&p));
            vec![]
        } else {
            std::fs::read(&p).unwrap()
        };
        rows.push((p, bytes));
    }
    rows.sort();
    rows
}

/// Check a live synthetic home, including empty folders, locks and link targets.
#[allow(dead_code)]
pub fn assert_damage(home: &Home, args: &[&str], expected: &str) {
    let before = data_tree(&home.data);
    let bin = home._dir.path().join("forbidden");
    std::fs::create_dir_all(&bin).unwrap();
    for tool in [
        "python",
        "python3",
        "uv",
        "open",
        "xdg-open",
        "osascript",
        "curl",
        "sendmail",
        "slack",
    ] {
        use std::os::unix::fs::PermissionsExt;
        let p = bin.join(tool);
        std::fs::write(&p, "#!/bin/sh\necho called > \"$HOME/called\"\nexit 70\n").unwrap();
        std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let mut cmd = Command::new(BIN);
    base(&mut cmd, home);
    let result = cmd.env("PATH", bin).args(args).output().unwrap();
    assert_eq!(
        String::from_utf8(result.stderr).unwrap(),
        format!("{expected}\n")
    );
    assert_eq!(result.status.code(), Some(1));
    assert!(result.stdout.is_empty());
    assert!(!home.home.join("called").exists());
    assert_eq!(data_tree(&home.data), before);
}

/// Damages the home, then requires exit 1, a stderr line that starts with
/// `want`, and every data file as it was (#2275).
#[allow(dead_code)]
pub fn assert_one_sentence(home: &Home, args: &[&str], want: &str, damage: impl FnOnce()) {
    restore(home);
    damage();
    let data = || {
        let mut rows = Vec::new();
        walk(&home.data, &home.data, &mut rows);
        rows.retain(|row| !row.starts_with("logs"));
        rows.sort();
        rows
    };
    let before = data();
    let mut cmd = Command::new(BIN);
    cmd.args(args);
    base(&mut cmd, home);
    cmd.current_dir(&home.data);
    let got = cmd.output().unwrap();
    let said = String::from_utf8_lossy(&got.stdout);
    let line = said.lines().last().unwrap_or_default();
    assert!(line.starts_with(want), "{want}: {said}");
    assert!(got.stderr.is_empty(), "{want}");
    assert_eq!(got.status.code(), Some(1), "{want}");
    assert_eq!(said.matches("error: ").count(), 1, "{said}");
    assert_eq!(data(), before, "{want}: wrote");
}

/// Verify the damage boundary alongside the existing Python control.
#[allow(dead_code)]
pub fn assert_repairs(home: &Home, args: &[&str], label: &str, damage: impl FnOnce()) {
    restore(home);
    damage();
    let mut cmd = Command::new(BIN);
    base(&mut cmd, home);
    let out = cmd.current_dir(&home.data).args(args).output().unwrap();
    assert_eq!(out.status.code(), Some(1), "{label}: {out:?}");
    assert!(out.stdout.is_empty(), "{label}: {out:?}");
    let err = String::from_utf8(out.stderr).unwrap();
    assert!(
        err.starts_with("error: ") && err.ends_with("). Nothing was changed.\n"),
        "{label}: {err}"
    );
}

#[allow(dead_code)]
pub fn assert_hands_over_damaged(home: &Home, args: &[&str], label: &str, damage: impl FnOnce()) {
    restore(home);
    damage();
    let mut before = Vec::new();
    walk(&home.data, &home.data, &mut before);
    let got = observe_current(home, args, &Side::Native);
    let mut after = Vec::new();
    walk(&home.data, &home.data, &mut after);
    assert_eq!(got.code, Some(64), "{label}: {args:?} served natively");
    assert!(got.stdout.is_empty() && got.events.is_empty(), "{label}");
    before.sort();
    after.sort();
    assert_eq!(after, before, "{label}: wrote before the hand-over");
}

pub fn walk(root: &Path, dir: &Path, out: &mut Vec<String>) {
    walk_with(root, dir, out, &[]);
}

pub fn review_code(stdout: &[u8]) -> &str {
    let preview = std::str::from_utf8(stdout).unwrap();
    let (_, tail) = preview.split_once("--review ").unwrap_or_default();
    tail.split_whitespace().next().unwrap_or_default()
}

// Intentional difference (#3202). Restore the old preview and inbox hints
// for recorded output only. map_issue_147 exercises the actual codes.
pub fn portable(mut text: String, aliases: &[(String, &'static str)]) -> String {
    if text.contains("add --yes --count") || text.contains("alike: careerbrew") {
        let code = regex::Regex::new(r" --review [a-f0-9]{8} to ").unwrap();
        text = code.replace_all(&text, " to ").into_owned();
        let hint = regex::Regex::new(
            r"(\d+) alike: careerbrew day accept-all (\S+) or careerbrew day dismiss-all \S+\)",
        )
        .unwrap();
        let old = "$1 alike: day accept-all or dismiss-all $2 --yes --count $1)";
        text = hint.replace_all(&text, old).into_owned();
    }
    for (value, label) in aliases {
        text = text.replace(value, label);
    }
    text
}

// Intentional difference #101: only Rust counts `work collect` per source.
// Its lines, its `sources` summary key and its file are left out of every
// comparison. `step_collect_101` checks all three.
pub const SOURCE_COUNTS_FILE: &str = "work/collect-counts.json";

pub fn run_page_summary(rel: &str) -> bool {
    rel.starts_with("out/reports/") && rel.ends_with(".json")
}

pub fn without_source_counts(text: &str) -> String {
    // Only `work collect` output and its run page summaries.
    let collect = text.contains("\"run\": \"work-collect\"")
        || text.lines().any(|line| {
            line.starts_with("work-collect: ")
                || line.starts_with("evidence: ") && line.ends_with(" source error(s)")
        });
    if !collect {
        return text.to_owned();
    }
    let counted = |line: &str| {
        line.starts_with("warning: fewer items than at the last collect: ")
            || line.strip_prefix("source ").is_some_and(|rest| {
                rest.trim_end().ends_with(" total") || rest.trim_end().ends_with(": failed")
            })
    };
    let mut out: String = text
        .split_inclusive('\n')
        .filter(|line| !counted(line))
        .collect();
    let key = ",\n \"sources\": [";
    if let Some(from) = out.find(key) {
        let list = from + key.len();
        let end = if out[list..].starts_with(']') {
            Some(list + 1)
        } else {
            out[list..].find("\n ]").map(|at| list + at + 3)
        };
        if let Some(end) = end {
            out.replace_range(from..end, "");
        }
    }
    out
}

/// A Mac has `osascript` in `/usr/bin` and a Linux recording machine has no notifier. On a
/// Mac, the tool path of this test then holds each system tool but that one. Call it before
/// the first home is prepared: one test runs in one process.
pub fn tools_without_popups() {
    if !cfg!(target_os = "macos") || std::env::var_os("CAREERBREW_TEST_TOOL_PATH").is_some() {
        return;
    }
    let tools = std::env::temp_dir().join("careerbrew-tools-without-popups");
    std::fs::create_dir_all(&tools).unwrap();
    for folder in ["/usr/bin", "/bin"] {
        for entry in std::fs::read_dir(folder).unwrap() {
            let entry = entry.unwrap();
            if entry.file_name() == "osascript" {
                continue;
            }
            let linked = std::os::unix::fs::symlink(entry.path(), tools.join(entry.file_name()));
            if let Err(error) = linked {
                assert_eq!(error.kind(), std::io::ErrorKind::AlreadyExists, "{error}");
            }
        }
    }
    std::env::set_var("CAREERBREW_TEST_TOOL_PATH", tools);
}

/// `git init` on a Mac adds two settings for its file system. Recorded answers come from
/// Linux, where Git writes neither.
pub fn as_linux_git_config(name: &str, bytes: Vec<u8>) -> Vec<u8> {
    if !cfg!(target_os = "macos") || !name.ends_with(".git/config") {
        return bytes;
    }
    match String::from_utf8(bytes) {
        Ok(text) => text
            .replace("\tignorecase = true\n", "")
            .replace("\tprecomposeunicode = true\n", "")
            .into_bytes(),
        Err(binary) => binary.into_bytes(),
    }
}

pub fn walk_with(
    root: &Path,
    dir: &Path,
    out: &mut Vec<String>,
    aliases: &[(String, &'static str)],
) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries {
        let path = entry.unwrap().path();
        if path.is_dir() {
            walk_with(root, &path, out, aliases);
        } else {
            let rel = path.strip_prefix(root).unwrap().display().to_string();
            let bytes = as_linux_git_config(&rel, std::fs::read(&path).unwrap_or_default());
            // Intentional difference #3: only Rust keeps the private links of
            // the public cards.
            // Intentional difference (#3138). Only the empty local end lock is new.
            if rel != "logs/events.jsonl"
                && !(rel == "logs/.day-end.lock" && bytes.is_empty())
                // Intentional difference (#3234). Rust adds these empty lock files.
                && !(PUBLICATION_LOCKS.contains(&rel.as_str()) && bytes.is_empty())
                && rel != SOURCE_COUNTS_FILE
                && rel != "tutor/public-links.json"
            {
                let bytes = match std::str::from_utf8(&bytes) {
                    Ok(text) if run_page_summary(&rel) => without_source_counts(text).into_bytes(),
                    _ => bytes,
                };
                let bytes = if aliases.is_empty() {
                    bytes
                } else {
                    match String::from_utf8(bytes) {
                        Ok(text) => portable(text, aliases).into_bytes(),
                        Err(binary) => binary.into_bytes(),
                    }
                };
                out.push(file_line(&portable(rel, aliases), &bytes));
            }
        }
    }
}

/// An event row without its clock fields (`ts`, `ms`).
pub fn normalize(row: &str) -> String {
    if row.contains("\"event\": \"workday.question\"") {
        let event: serde_json::Value = serde_json::from_str(row).unwrap();
        let stamp = event["ts"].as_str().unwrap();
        assert!(
            stamp.ends_with('Z') && chrono::DateTime::parse_from_rfc3339(stamp).is_ok(),
            "workday question event UTC stamp: {stamp}"
        );
    }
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

/// Intentional difference #57. Keep Python's row bytes in pipe and terminal
/// recordings. Only the CLI wraps list answers in an object.
pub fn named_json_list(args: &[&str], answer: &mut serde_json::Value) {
    let Some(rows) = answer.as_str().filter(|s| s.starts_with('[')) else {
        return;
    };
    if !args.contains(&"--json") {
        return;
    }
    let key = match args {
        ["actions", ..] => "actions",
        ["cards", "next" | "explain-queue", ..] => "cards",
        ["learn", "replay", "list", ..] => "replays",
        ["report", "list", ..] => "reports",
        ["signals", ..] => "signals",
        ["work", "project", "list", ..] => "projects",
        ["work", "team", "list", ..] => "members",
        _ => return,
    };
    *answer = format!("{{\"{key}\": {}}}\n", rows.trim_end()).into();
}

/// Multi-command recordings store stdout without argv. Check the #57 key
/// while the flow still knows the command, then compare the exact row bytes.
pub fn recorded_flow_rows(args: &[&str], stdout: &mut String) {
    if args == ["config", "show"]
        || (args.starts_with(&["report", "latest"]) && !args.contains(&"--json"))
    {
        *stdout = before_command_labels(stdout);
    }
    // Intentional Rust difference (#3258). python_removal_ready checks the new line.
    if args == ["plugin", "list"] {
        *stdout = stdout
            .split_inclusive('\n')
            .filter(|line| !line.starts_with("python inventory v2: "))
            .collect();
        return;
    }
    if !args.contains(&"--json") {
        return;
    }
    let prefix = match args {
        ["cards", "next" | "explain-queue", ..] => "{\"cards\": ",
        ["work", "project", "list", ..] => "{\"projects\": ",
        _ => return,
    };
    let rows = stdout
        .strip_prefix(prefix)
        .and_then(|s| s.strip_suffix("}\n"))
        .unwrap_or_else(|| panic!("missing list object for {args:?}"));
    *stdout = format!("{rows}\n");
}

/// Intentional difference (#2959). Compare the rest of each recorded line
/// byte for byte. map_2531_run_pages checks the new labels on actual stdout.
pub fn before_command_labels(text: &str) -> String {
    if matches!(
        text,
        "no run pages yet: run `careerbrew review` to make a page.\n"
            | "no run pages yet: run `careerbrew review` to make a page. Pages are off, so first run `careerbrew config set run_pages true`.\n"
    ) {
        return "no run pages yet: run scripts/checkup.sh, `careerbrew`, or `careerbrew review` (the run_pages setting must be on)\n".to_owned();
    }
    if text.starts_with("live feed: ") {
        return text.replacen("\n  Not stored: chat\n", "\n  not_stored: chat\n", 1);
    }
    if text.starts_with("page: ") {
        return text
            .replacen("\nCheckup: Blocked at ", "\ncheckup: blocked at ", 1)
            .replacen("\nReview: OK at ", "\nreview: ok at ", 1)
            .replacen("\n[REDACTED]: OK at ", "\n[REDACTED]: ok at ", 1)
            .replacen(
                "\nWork collect: Blocked at ",
                "\nwork-collect: blocked at ",
                1,
            )
            .replacen("\nPlugin new: Blocked at ", "\nplugin-new: blocked at ", 1);
    }
    if text.contains("run page(s) in ") {
        let mut out = text.to_owned();
        let width = text
            .lines()
            .filter_map(|line| line.find(']'))
            .max()
            .unwrap_or(0)
            + 1;
        for (name, id, status) in [
            ("Review", "review-20261119-080000", "OK"),
            ("Checkup", "checkup-20261120-090000", "Blocked"),
        ] {
            let name = format!("{name} [{id}]");
            out = out.replace(
                &format!("{name:<width$} {status:<8} "),
                &format!("{id:<36} {:<8} ", status.to_ascii_lowercase()),
            );
        }
        return out;
    }
    if text.starts_with("jobs_weakest_first ") {
        // The first setting has a nonempty list representation. Its value
        // starts one space beyond the widest displayed key.
        let first = text.lines().next().unwrap();
        let width = first.len() - first["jobs_weakest_first".len()..].trim_start().len() - 1;
        return text
            .split_inclusive('\n')
            .map(|line| {
                if let Some(rest) = line.strip_prefix("Standup window [standup_window] ") {
                    return format!("standup_window     {}", rest.trim_start())
                        .replace("Previous day [previous-day]", "previous-day")
                        .replace("Since last [since-last]", "since-last")
                        .replace("Previous day ", "previous-day ");
                }
                if let Some(rest) = line.strip_prefix("Notify backend [notify_backend] ") {
                    return format!("notify_backend     {}", rest.trim_start())
                        .replace("Terminal notifier [terminal-notifier]", "terminal-notifier");
                }
                let Some((key, tail)) = line.split_once(' ') else {
                    return line.to_owned();
                };
                // Redaction runs after padding. These fixture keys have
                // nonempty values, so count the spaces that survived.
                let remove = if key.contains("[REDACTED]") {
                    (tail.len() - tail.trim_start().len()).min(width.saturating_sub(18))
                } else {
                    width.saturating_sub(key.len().max(18))
                };
                match tail.strip_prefix(&" ".repeat(remove)) {
                    Some(rest) if key == "checkup_artifact_url" => {
                        format!("{key} {}", recorded_config_help(rest))
                    }
                    Some(rest) => format!("{key} {rest}"),
                    None => line.to_owned(),
                }
            })
            .collect();
    }
    text.to_owned()
}

pub fn observe(home: &Home, args: &[&str], side: &Side) -> Observed {
    restore(home);
    observe_current(home, args, side)
}

/// Observe after the caller restores the home and acquires any fixture locks.
pub fn observe_current(home: &Home, args: &[&str], side: &Side) -> Observed {
    observe_configured(home, args, side, |_| {})
}

pub fn native_command(home: &Home, args: &[&str]) -> Command {
    let mut cmd = if args.starts_with(&["day", "start"]) {
        Command::new(&home.day_start_bin)
    } else {
        Command::new(BIN)
    };
    cmd.args(args);
    base(&mut cmd, home);
    if args.starts_with(&["work", "start"]) {
        // A test that needs a server supplies its own PATH after this call.
        cmd.env("PATH", home._dir.path().join("no-hosts"));
    }
    cmd
}

/// Configure a single child process after applying the shared test environment.
pub fn observe_configured(
    home: &Home,
    args: &[&str],
    side: &Side,
    configure: impl FnOnce(&mut Command),
) -> Observed {
    let mut cmd = match side {
        Side::Python | Side::Console => {
            let mut cmd = python(home, args);
            if matches!(side, Side::Python) {
                cmd.env("CAREERBREW_NATIVE", "off");
            } else {
                cmd.env("CAREERBREW_NATIVE_BIN", &home.console_bin);
            }
            // The console script runs a forced or update-only start itself.
            let python_runs = matches!(side, Side::Python)
                || (args.starts_with(&["day", "start"])
                    && args
                        .iter()
                        .any(|a| matches!(*a, "--update-only" | "--force")));
            // Each side expects its own checkout (`update_checkout`).
            let top = home.env.iter().find(|(key, _)| key == "PYTHON_TOP");
            if let Some((_, top)) = top.filter(|_| python_runs) {
                cmd.env("FAKE_TOP", top);
            }
            cmd
        }
        Side::Native => native_command(home, args),
    };
    configure(&mut cmd);
    let mut got = observation(home, cmd.output().unwrap());
    compare_python_files(args, got.code, &mut got.files);
    got
}

// Only the Rust Slack preview writes this extra record (#1766).
// step_day_send checks it separately against the next confirmation.
fn compare_python_files(args: &[&str], code: Option<i32>, files: &mut Vec<String>) {
    // Intentional Rust difference (#58). session_ask_complete checks the receipts.
    if args.starts_with(&["draft", "replace"]) || args.starts_with(&["work", "live", "cycle"]) {
        files.retain(|line| !(line.starts_with("drafts/waiting/") && line.contains(".json ")));
    }
    if args.starts_with(&["day", "send"]) && code == Some(2) && !args.contains(&"--yes") {
        files.retain(|line| !line.starts_with("day/slack-preview.json "));
    }
}

pub fn observed_files(home: &Home) -> Vec<String> {
    let mut files = Vec::new();
    walk_with(&home.data, &home.data, &mut files, &home.aliases);
    // Sealed plan recordings compare sizes. Re-seal the old spelling
    // with the synthetic key so the padding is measured the same way.
    for line in &mut files {
        let Some((rel, _)) = line.split_once(' ') else {
            continue;
        };
        let work = rel.contains("day/work-2");
        if !work && !rel.starts_with("day/plan-") {
            continue;
        }
        let Ok(raw) = std::fs::read(home.data.join(rel)) else {
            continue;
        };
        if !raw.starts_with(careerbrew_vault::MAGIC) {
            continue;
        }
        let Ok(key) =
            careerbrew_vault::synthetic::key_for_data(&home.data, Path::new(&home.key), false)
        else {
            continue;
        };
        let Ok(plain) = careerbrew_vault::open(Some(&key), &raw) else {
            continue;
        };
        let Ok(text) = std::str::from_utf8(&plain) else {
            continue;
        };
        let original = if work {
            before_schema(text)
        } else {
            before_816(rel, text)
        };
        if original != text {
            *line = file_line(
                rel,
                &careerbrew_vault::seal(&key, original.as_bytes()).unwrap(),
            );
        }
    }
    for line in &mut files {
        if line.starts_with("work/live/state.json ") {
            without_history_record(home, line);
        }
    }
    files
}

/// Intentional difference (#3242): the native live state also records the
/// history files it last read; Python wrote no such key. `step_rust14` checks
/// that record, and the file comparisons leave it out.
fn without_history_record(home: &Home, line: &mut String) {
    use careerbrew_vault::{canon::Canon, json_yaml};
    const STATE: &str = "work/live/state.json";
    let Ok(raw) = std::fs::read(home.data.join(STATE)) else {
        return;
    };
    let key = raw.starts_with(careerbrew_vault::MAGIC).then(|| {
        careerbrew_vault::synthetic::key_for_data(&home.data, Path::new(&home.key), false).unwrap()
    });
    let plain = match &key {
        Some(key) => careerbrew_vault::open(Some(key), &raw).unwrap(),
        None => raw,
    };
    let Ok(Ok(Canon::Map(mut state))) = std::str::from_utf8(&plain).map(json_yaml::json_read)
    else {
        return;
    };
    let before = state.len();
    state.retain(|(name, _)| *name != Canon::Str("history".into()));
    if state.len() == before {
        return;
    }
    let text = json_yaml::json_write(&Canon::Map(state)).unwrap();
    *line = match &key {
        Some(key) => file_line(
            STATE,
            &careerbrew_vault::seal(key, text.as_bytes()).unwrap(),
        ),
        None => file_line(STATE, text.as_bytes()),
    };
}

pub fn observation(home: &Home, output: std::process::Output) -> Observed {
    let mut files = observed_files(home);
    // A sealed day record embeds the checkout path. Compare its normalized
    // contents and verify that it stayed sealed, even if the path grew.
    if home.aliases.iter().any(|(_, label)| *label == "<repo>") {
        for line in &mut files {
            let rel = line.split_once(' ').unwrap().0;
            if rel.starts_with("day/work-")
                && rel.ends_with(".json")
                && !home.data.join(".plaintext").exists()
            {
                let path = home.data.join(rel);
                let raw = std::fs::read(&path).unwrap();
                assert!(raw.starts_with(b"CBV1\n") || raw.starts_with(b"gAAAAA"));
                let keys = |create| {
                    careerbrew_vault::synthetic::key_for_data(
                        &home.data,
                        Path::new(&home.key),
                        create,
                    )
                };
                let text = careerbrew_vault::store::Store::new(&home.data, true, &keys)
                    .read_text(&path, None, false)
                    .unwrap()
                    .unwrap();
                *line = format!(
                    "{} sealed",
                    file_line(rel, portable(text, &home.aliases).as_bytes())
                );
            }
        }
    }
    let mut stdout = portable(
        without_source_counts(&String::from_utf8(output.stdout).unwrap()),
        &home.aliases,
    );
    plain_proof_answer(home, &mut stdout, &mut files);
    files.sort();
    let events = std::fs::read_to_string(home.data.join("logs/events.jsonl"))
        .unwrap_or_default()
        .lines()
        .map(normalize)
        .collect();
    Observed {
        code: output.status.code(),
        stdout,
        files,
        events,
    }
}

/// #673 intentional difference: proof ids and snapshot names are keyed.
/// Answers recorded from Python hold plain hashes, so give each keyed name its
/// plain one. `snapshots` holds the name and text of each file.
pub fn plain_proof_names(rows: &str, snapshots: &[(String, String)]) -> Vec<(String, String)> {
    let mut names: Vec<_> = snapshots
        .iter()
        .filter(|(name, _)| name.starts_with('k') && name.len() == 65)
        .map(|(name, text)| (name.clone(), careerbrew_day::sha256_hex(text)))
        .collect();
    for row in rows.lines() {
        let Ok(row) = serde_json::from_str::<serde_json::Value>(row) else {
            continue;
        };
        if let (Some(id), Some(key)) = (row["id"].as_str(), row["key"].as_str()) {
            if id.len() == 17 {
                let plain = format!("p{}", &careerbrew_day::sha256_hex(key)[..10]);
                names.push((id.to_owned(), plain));
            }
        }
    }
    names
}

/// `text` with its plain proof names, and without the moved ids.
pub fn with_plain_names(text: &str, names: &[(String, String)]) -> String {
    const MOVED: &str = ", \"old_id\": \"";
    let mut out = text.to_owned();
    while let Some(at) = out.find(MOVED) {
        let value = at + MOVED.len();
        let Some(end) = out[value..].find('"') else {
            break;
        };
        out.replace_range(at..value + end + 1, "");
    }
    for (keyed, plain) in names {
        out = out.replace(keyed, plain);
    }
    out
}

fn plain_proof_answer(home: &Home, stdout: &mut String, files: &mut Vec<String>) {
    let folder = home.data.join("work/proofs");
    if !folder.join("id.key").exists() {
        return;
    }
    let keys = |create| {
        careerbrew_vault::synthetic::key_for_data(&home.data, Path::new(&home.key), create)
    };
    let store = careerbrew_vault::store::Store::new(&home.data, true, &keys);
    let read = |path: &Path| store.read_text(path, None, false).ok().flatten();
    let records = folder.join("records.jsonl");
    let rows = read(&records).unwrap_or_default();
    let snapshots: Vec<_> = std::fs::read_dir(folder.join("snapshots"))
        .into_iter()
        .flatten()
        .filter_map(|entry| {
            let path = entry.unwrap().path();
            let name = path.file_stem()?.to_str()?.to_owned();
            Some((name, read(&path)?))
        })
        .collect();
    let names = plain_proof_names(&rows, &snapshots);
    *stdout = with_plain_names(stdout, &names);
    files.retain(|line| !line.starts_with("work/proofs/id.key "));
    for line in files.iter_mut() {
        if line.starts_with("work/proofs/records.jsonl ") {
            let raw = std::fs::read(&records).unwrap();
            let text = with_plain_names(&rows, &names);
            // A sealed line holds only a length, which grows in steps: seal again.
            *line = if raw.starts_with(b"CBV1\n") || raw.starts_with(b"gAAAAA") {
                let key = keys(false).unwrap();
                let sealed = careerbrew_vault::seal(&key, text.as_bytes()).unwrap();
                file_line("work/proofs/records.jsonl", &sealed)
            } else {
                let text = portable(text, &home.aliases);
                file_line("work/proofs/records.jsonl", text.as_bytes())
            };
        } else {
            *line = with_plain_names(line, &names);
        }
    }
}

/// Wait until a Linux child has opened the lock still held by the fixture.
#[cfg(target_os = "linux")]
pub fn waiting_on_lock(child: &std::process::Child, lock: &Path) -> bool {
    let lock = lock.canonicalize().unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    let fds = format!("/proc/{}/fd", child.id());
    loop {
        if std::fs::read_dir(&fds)
            .into_iter()
            .flatten()
            .filter_map(Result::ok)
            .any(|fd| std::fs::read_link(fd.path()).as_ref().ok() == Some(&lock))
        {
            return true;
        }
        if std::time::Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

pub fn argv(name: &str) -> Vec<&str> {
    name.split('.').collect()
}

/// Runs `argv` under a pseudo-terminal and prints what it wrote (with
/// `\r\n` as `\n`); exits with its exit code.
pub const PTY: &str = "import os, pty, signal, sys\ntyped = os.environ.pop('PTY_REPLIES', None)\nreplies = [] if typed is None else typed.split(',')\nsent = 0\npid, fd = pty.fork()\nif pid == 0:\n    os.execv(sys.argv[1], sys.argv[1:])\nsignal.alarm(120)\nout = b''\nwhile True:\n    try:\n        chunk = os.read(fd, 65536)\n    except OSError:\n        break\n    if not chunk:\n        break\n    out += chunk\n    if typed is not None and sent == 0 and out.endswith(b'(hidden): '):\n        os.write(fd, replies[0].encode() + b'\\n')\n        sent = 1\n    while typed is not None and out.endswith(b') ') and out.count(b'Enter=') > sent:\n        os.write(fd, (replies[sent] if sent < len(replies) else '').encode() + b'\\n')\n        sent += 1\n_, status = os.waitpid(pid, 0)\nsys.stdout.write(out.decode().replace('\\r\\n', '\\n'))\nsys.exit(os.waitstatus_to_exitcode(status))\n";

pub fn terminal_pair() -> (std::fs::File, std::fs::File) {
    use std::{
        fs::File,
        os::fd::{AsRawFd, FromRawFd},
        ptr,
    };
    let (mut master, mut slave) = (-1, -1);
    // SAFETY: both descriptors are writable. Request default terminal settings.
    let opened = unsafe {
        libc::openpty(
            &mut master,
            &mut slave,
            ptr::null_mut(),
            ptr::null_mut(),
            ptr::null_mut(),
        )
    };
    assert_eq!(opened, 0, "{}", std::io::Error::last_os_error());
    // SAFETY: openpty returned two fresh descriptors. Transfer each exactly once.
    let pair = unsafe { (File::from_raw_fd(master), File::from_raw_fd(slave)) };
    for file in [&pair.0, &pair.1] {
        // SAFETY: file owns this descriptor throughout the call.
        let rc = unsafe { libc::fcntl(file.as_raw_fd(), libc::F_SETFD, libc::FD_CLOEXEC) };
        assert_eq!(rc, 0, "{}", std::io::Error::last_os_error());
    }
    pair
}

/// Capture the native binary through a real terminal in Python-free suites.
pub fn native_terminal(home: &Home, args: &[&str]) -> Observed {
    native_terminal_typed(home, args, "")
}

/// `native_terminal` with `typed` waiting on the terminal for the command.
pub fn native_terminal_typed(home: &Home, args: &[&str], typed: &str) -> Observed {
    restore(home);
    terminal_current_typed(home, args, typed)
}

/// `native_terminal` on the home as it is now, without the restore.
#[allow(dead_code)]
pub fn terminal_current(home: &Home, args: &[&str]) -> Observed {
    terminal_current_typed(home, args, "")
}

pub const TERMINAL_READ_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(120);

pub fn read_terminal_into(
    reader: &mut (impl std::io::Read + std::os::fd::AsRawFd),
    output: &mut Vec<u8>,
) {
    use std::time::Instant;

    // Share one deadline across retries, even if readiness changes before read.
    let deadline = Instant::now() + TERMINAL_READ_TIMEOUT;
    let mut chunk = [0; 4096];
    loop {
        match reader.read(&mut chunk) {
            Ok(0) => return,
            Ok(n) => {
                output.extend_from_slice(&chunk[..n]);
                continue;
            }
            // Linux reports EIO after the last slave handle closes.
            Err(err) if err.raw_os_error() == Some(libc::EIO) => return,
            Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {}
            Err(err) => panic!("terminal read failed: {err}"),
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        let timeout = i32::try_from(remaining.as_millis()).unwrap();
        assert!(timeout > 0, "terminal read timed out");
        let mut fd = libc::pollfd {
            fd: reader.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        // SAFETY: poll receives one initialized entry for the open reader.
        let ready = unsafe { libc::poll(&mut fd, 1, timeout) };
        assert!(
            ready >= 0,
            "terminal poll failed: {}",
            std::io::Error::last_os_error()
        );
        assert!(ready > 0, "terminal read timed out");
    }
}

/// A child that is killed and reaped when a test leaves early, by a panic too.
#[allow(dead_code)]
pub struct Reaped(pub std::process::Child);

impl Drop for Reaped {
    fn drop(&mut self) {
        // After a normal end both calls only give the known status.
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Reads the terminal until the child has ended and nothing waits, at the latest
/// until `deadline`. The caller keeps a slave handle open: a Mac drops unread
/// output at the last close, and there a child may not end before its output is
/// read.
#[allow(dead_code)]
pub fn read_terminal_until_end(
    reader: &mut std::fs::File,
    child: &mut Reaped,
    output: &mut Vec<u8>,
    deadline: std::time::Instant,
) -> std::process::ExitStatus {
    use std::{io::Read, os::fd::AsRawFd};

    let mut chunk = [0; 4096];
    let mut status = None;
    loop {
        assert!(
            std::time::Instant::now() < deadline,
            "the child stayed; read {:?}",
            String::from_utf8_lossy(output)
        );
        let mut fd = libc::pollfd {
            fd: reader.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        // SAFETY: poll receives one initialized entry for the open reader.
        if unsafe { libc::poll(&mut fd, 1, 10) } > 0 {
            let read = reader.read(&mut chunk).unwrap();
            output.extend_from_slice(&chunk[..read]);
        } else if let Some(status) = status {
            return status;
        } else {
            // One more poll after the end takes what the child wrote last.
            status = child.0.try_wait().unwrap();
        }
    }
}

pub fn read_terminal(reader: &mut (impl std::io::Read + std::os::fd::AsRawFd)) -> String {
    // A non-blocking read can stop in the middle of a UTF-8 character.
    let mut output = Vec::new();
    read_terminal_into(reader, &mut output);
    String::from_utf8(output).unwrap()
}

fn terminal_current_typed(home: &Home, args: &[&str], typed: &str) -> Observed {
    use std::io::Write;
    let (mut reader, terminal) = terminal_pair();
    reader.write_all(typed.as_bytes()).unwrap();
    let mut cmd = Command::new(BIN);
    base(&mut cmd, home);
    let mut child = cmd
        .args(args)
        .stdin(terminal.try_clone().unwrap())
        .stdout(terminal.try_clone().unwrap())
        .stderr(terminal)
        .spawn()
        .unwrap();
    drop(cmd);
    let output = read_terminal(&mut reader);
    let code = child.wait().unwrap().code();
    let mut files = observed_files(home);
    compare_python_files(args, code, &mut files);
    files.sort();
    let events = std::fs::read_to_string(home.data.join("logs/events.jsonl"))
        .unwrap_or_default()
        .lines()
        .map(normalize)
        .collect();
    Observed {
        code,
        stdout: portable(output.replace("\r\n", "\n"), &home.aliases),
        files,
        events,
    }
}

/// `observe` with stdout on a terminal.
pub fn observe_tty(h: &Home, args: &[&str], side: &Side) -> Observed {
    observe_typed(h, args, side, None)
}

/// `observe_tty` that answers each whole `Enter=…) ` prompt with the next reply of the
/// comma-separated list, and with an empty line after the last one.
pub fn observe_typed(h: &Home, args: &[&str], side: &Side, replies: Option<&str>) -> Observed {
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
    if let Some(replies) = replies {
        cmd.env("PTY_REPLIES", replies);
    }
    match side {
        Side::Python => {
            cmd.env("CAREERBREW_NATIVE", "off");
        }
        Side::Console => {
            cmd.env("CAREERBREW_NATIVE_BIN", &h.console_bin);
        }
        Side::Native => {}
    }
    let output = cmd.output().unwrap();
    let mut files = Vec::new();
    walk_with(&h.data, &h.data, &mut files, &h.aliases);
    files.sort();
    let events = std::fs::read_to_string(h.data.join("logs/events.jsonl"))
        .unwrap_or_default()
        .lines()
        .map(normalize)
        .collect();
    Observed {
        code: output.status.code(),
        stdout: portable(String::from_utf8(output.stdout).unwrap(), &h.aliases),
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
    check_tty_refusal(observe_tty(h, args, &Side::Native), label);
}

pub fn native_tty_refusal(h: &Home, args: &[&str], label: &str) {
    check_tty_refusal(native_terminal(h, args), label);
}

fn check_tty_refusal(direct: Observed, label: &str) {
    assert_eq!(direct.code, Some(64), "{label}: served natively");
    // On a terminal, stderr shares the pty, so the hand-over notice is the
    // only line allowed.
    assert!(
        direct
            .stdout
            .lines()
            .all(|line| line.starts_with("native: unsupported") || line.starts_with("refused: "))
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

/// A fake git: careerbrew's own checkout (`FAKE_TOP`, origin `FAKE_URL`),
/// and a second one at `FAKE_OTHER` (origin `FAKE_OTHER_URL`), told apart
/// by the `-C` folder. Both are current; any other git call fails.
const DAY_GIT: &str = r#"dir=""
while [ "$1" = -C ]; do dir="$2"; shift 2; done
top="$FAKE_TOP"; url="$FAKE_URL"
if [ -n "$FAKE_OTHER" ]; then
  case "$dir" in "$FAKE_OTHER"|"$FAKE_OTHER"/*) top="$FAKE_OTHER"; url="$FAKE_OTHER_URL" ;; esac
fi
case "$*" in
"rev-parse --show-toplevel") echo "$top" ;;
"config --get remote.origin.url") if [ -n "$url" ]; then echo "$url"; else exit 1; fi ;;
"rev-parse --short=12 HEAD") echo 111111111111 ;;
"symbolic-ref --quiet --short HEAD") echo main ;;
"rev-parse --abbrev-ref --symbolic-full-name @{u}") echo origin/main ;;
"status --porcelain --untracked-files=no") : ;;
"fetch --quiet --no-tags") exit 0 ;;
"rev-list --left-right --count HEAD...@{u}") printf '0\t0\n' ;;
*) exit 1 ;;
esac"#;

/// Give both day-run suites the same synthetic checkout and shell tools.
pub fn day_tools(mut h: Home) -> Home {
    use std::os::unix::fs::PermissionsExt;
    // Check preflight with the same synthetic PATH on both hosts.
    h.path = "/nonexistent".into();
    fake_tools(
        &mut h,
        &[
            ("git", DAY_GIT),
            ("uv", "exit 0"),
            ("bash", "exit 0"),
            ("true", "exit 0"),
            ("sed", "echo GNU"),
            ("sh", r#"exec /bin/sh "$@""#),
        ],
    );
    let bin = h._dir.path().join("launcher-bin");
    std::fs::create_dir_all(&bin).unwrap();
    let launcher = bin.join("careerbrew");
    std::fs::write(
        &launcher,
        "#!/bin/sh\n# careerbrew launcher, written by scripts/install-launcher.sh\n",
    )
    .unwrap();
    std::fs::set_permissions(&launcher, std::fs::Permissions::from_mode(0o755)).unwrap();
    let top = repo().display().to_string();
    h.aliases.push((top.clone(), "<repo>"));
    native_checkout(&mut h);
    with_env(&mut h, "FAKE_TOP", &top);
    with_env(
        &mut h,
        "FAKE_URL",
        "git@github.com:synth-owner/careerbrew.git",
    );
    with_env(&mut h, "CAREERBREW_BIN_DIR", &bin.display().to_string());
    with_env(&mut h, "CAREERBREW_NATIVE_PYTHON", "/nonexistent/python");
    h
}

/// The reference and the binary can come from separate checkouts.
/// Give native commands their own knowledge files and step paths,
/// including when the pinned console starts the binary.
pub fn native_checkout(h: &mut Home) {
    use std::os::unix::fs::PermissionsExt;
    let built = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap();
    h.aliases.push((built.display().to_string(), "<repo>"));
    with_env(h, "CAREERBREW_NATIVE_REPO", built.to_str().unwrap());
    if built != repo() {
        // The pinned console supplies its own root. Restore the native
        // build root so public_about can validate the compiled step paths.
        let launcher = h._dir.path().join("step-bin");
        std::fs::write(
            &launcher,
            r#"#!/bin/sh
export CAREERBREW_NATIVE_REPO="$BUILD_ROOT"
exec "$STEP_BIN" "$@"
"#,
        )
        .unwrap();
        std::fs::set_permissions(&launcher, std::fs::Permissions::from_mode(0o755)).unwrap();
        with_env(h, "BUILD_ROOT", built.to_str().unwrap());
        with_env(h, "STEP_BIN", BIN);
        h.console_bin = launcher;
    }
}

#[allow(dead_code)]
pub fn assert_field_machine_label(label: &str, salt: &str) {
    let output = Command::new("/usr/bin/uname").arg("-n").output().unwrap();
    assert!(output.status.success());
    let node = std::str::from_utf8(&output.stdout)
        .unwrap()
        .trim_end_matches('\n');
    let digest = careerbrew_policy::canary::sha256_hex(&format!("{}:{node}", salt.trim()));
    assert!(
        label == format!("m-{}", &digest[..10]),
        "field label must match the salt and host"
    );
}

/// An invalid group invocation can add only its local, content-free tally.
/// Compare directories and links as well as the contents of every file.
pub fn parser_output(
    home: &Home,
    command: &mut Command,
    invalid: bool,
    allowed: &[&str],
) -> std::process::Output {
    restore(home);
    let live = home.home.parent().unwrap();
    let tally = home.home.join(".local/state/careerbrew/handovers");
    let args: Vec<_> = command
        .get_args()
        .map(|a| a.to_str().unwrap().to_owned())
        .collect();
    let before = invalid.then(|| {
        std::fs::create_dir_all(&tally).unwrap();
        data_tree(live)
    });
    let out = command
        .env("CAREERBREW_EVENTS", if invalid { "on" } else { "off" })
        .output()
        .unwrap();
    if let Some(mut expected) = before {
        if args
            .iter()
            .find(|word| !word.starts_with('-'))
            .map(String::as_str)
            != Some("backup")
        {
            let count = std::fs::read_dir(tally)
                .unwrap()
                .next()
                .expect("missing tally")
                .unwrap()
                .path();
            chrono::NaiveDate::parse_from_str(
                count.file_name().unwrap().to_str().unwrap(),
                "%Y-%m-%d",
            )
            .unwrap();
            let bytes = std::fs::read(&count).unwrap();
            assert!(
                allowed
                    .iter()
                    .any(|name| bytes == format!("{name}\tpipe\tnative\n").as_bytes()),
                "{args:?}"
            );
            expected.push((count, bytes));
            expected.sort();
        }
        let after = data_tree(live);
        assert!(
            after.iter().all(
                |(path, bytes)| !path.to_string_lossy().contains("syntheticprobe")
                    && !bytes
                        .windows(b"syntheticprobe".len())
                        .any(|w| w == b"syntheticprobe")
            ),
            "{args:?}"
        );
        assert_eq!(after, expected, "{args:?}");
    }
    out
}

/// The draft's save time comes from the file clock, so no record holds it.
#[allow(dead_code)]
pub fn still(body: &str) -> String {
    const KEY: &str = "\"updated_at\": \"";
    let mut parts = body.split(KEY);
    let mut out = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        let rest = part.find('"').map_or("", |at| &part[at..]);
        out = format!("{out}{KEY}<saved>{rest}");
    }
    out
}

/// Options that the recorded Python help does not know: a project level and a
/// meeting window (#20, #21), `--ask` on a promise (#119), and the session
/// options `--always-on` (#144) and `--archived` (#145). Newer text, then the
/// recorded text.
const NEWER_OPTIONS: &[(&str, &str)] = &[
    // #3170: the recorded settings-only parser predates score transfer.
    ("sync export [-h] [--scores] file", "sync export [-h] file"),
    ("sync import [-h] [--scores] file", "sync import [-h] file"),
    ("  --scores    transfer only public lesson scores in either direction\n", ""),
    (" [--review REVIEW]", ""),
    ("  --review REVIEW  eight-character code from the group preview\n", ""),
    (" --review <preview code>", ""),
    // #3053: the block of native options below four recorded help pages.
    (
        "\nnative options:\n  --gate  run alone: update clean checkouts and recall the last work day\n",
        "",
    ),
    (
        "\nnative options:\n  --daily  show the one lesson of your local day\n",
        "",
    ),
    (
        "\nnative options:\n  --check DRAFT  give each claim of a draft file a status and a rating\n  --one-to-one   show the manager-review predictions and their misses\n  --week-page    put the last sent update on the week page\n  --prep         write the one-screen page for the next one-to-one\n",
        "",
    ),
    (
        "\nnative options:\n  --fill  monthly with --month YYYY-MM: draft the row of that month\n",
        "",
    ),
    // #33: crucial documents.
    (
        "\n                                      [--crucial {on,off}]\n                                      [--changed-at CHANGED_AT]",
        "",
    ),
    (
        "  --crucial {on,off}   doc only: each watch pass checks a crucial document for\n                       a change\n  --changed-at CHANGED_AT\n                       ISO change time of a crucial remote document, from the\n                       agent or a connector\n",
        "",
    ),
    ("\n                                   [--focus FOCUS]", ""),
    (
        "  --focus FOCUS         focus or background: which projects matter now (none\n                        clears)\n",
        "",
    ),
    ("\n                                   [--window-before WINDOW_BEFORE]", ""),
    ("\n                                   [--window-days WINDOW_DAYS]", ""),
    (
        "  --window-before WINDOW_BEFORE\n                        open sessions only before a meeting whose title has\n                        this text (none clears)\n",
        "",
    ),
    (
        "  --window-days WINDOW_DAYS\n                        how many workdays before the meeting the window opens\n                        (default 1)\n",
        "",
    ),
    (" [--parent PARENT] [--ask]\n", " [--parent PARENT]\n"),
    ("  --ask            you asked and wait for an answer\n", ""),
    (
        " [--id ID] [--always-on] [--json]\n                                    project\n",
        " [--id ID] [--json] project\n",
    ),
    (
        "  project      the project's name (careerbrew work project list)\n\noptions:\n  -h, --help   show this help message and exit\n  --id ID      the agent tool's own id for the new session (not needed to get\n               the live one)\n  --always-on  the session keeps one background watch with a 30 minute\n               heartbeat; the watch pass names it when stuck\n",
        "  project     the project's name (careerbrew work project list)\n\noptions:\n  -h, --help  show this help message and exit\n  --id ID     the agent tool's own id for the new session (not needed to get\n              the live one)\n",
    ),
    (" [--json] [--archived ID]\n", " [--json]\n"),
    (
        "  --archived ID         pass: the id of a session the app shows as archived\n                        (give it more than once); its handoff is saved, then\n                        it is ended\n",
        "",
    ),
    (" [--go-back] [--take-next-version]", ""),
    ("  --go-back      restore and hold the previous version on request\n  --take-next-version  release the hold and update on request\n",""),
    // #3166 adds options to day start, without a new command.
    (" [--loaded-stamp STAMP:KEY[:UNIX_SECONDS]] [--go-on]", ""),
    ("  --loaded-stamp STAMP:KEY[:UNIX_SECONDS]  check the loaded chat before work\n  --go-on        accept this chat’s pending restart warning after consent\n",""),
    (" [--sources]", ""),
    (
        "  --sources            print what to write the update from; sends nothing\n",
        "",
    ),
    // #3160: recorded help predates timed owner questions.
    ("stamp,due,recheck,", "stamp,recheck,"),
    ("stamp, due, recheck,", "stamp, recheck,"),
    ("    due                 recheck and show questions due now\n", ""),
    ("                                   [--urgent {leak,main-broken}]\n", ""),
    ("  --urgent {leak,main-broken}\n                     ask now for a leak or after an hour for a broken main branch\n", ""),
    // #170: the native command `day budget`, in the group's page and errors.
    (",loop,budget}", ",loop}"),
    (", loop, budget)", ", loop)"),
    (
        "\n    budget              the monthly AI budget: save what the agent's usage\n                        tool reports, or show it with the month-end projection",
        "",
    ),
    // #2: a project's goal and its status line of the day.
    ("\n                                   [--goal GOAL]", ""),
    (
        "  --goal GOAL           the goal this project is under (none clears)\n",
        "",
    ),
    (
        " [--goal GOAL]\n                             [--goal-line GOAL_LINE]",
        "",
    ),
    (
        "  --goal GOAL           a goal of your projects, for its status line\n  --goal-line GOAL_LINE\n                        one line: where that goal stands today (empty clears\n                        it)\n",
        "",
    ),
    // #414: the native command `jobs levels-sign-in`.
    (",levels,levels-sign-in,", ",levels,"),
    (", levels, levels-sign-in, ", ", levels, "),
    (
        "    levels-sign-in      sign in to levels.fyi once, so pay bands need no\n                        token typed by hand; --revoke signs out\n",
        "",
    ),
    (",label,teacher,tokens,", ",label,tokens,"),
    (", label, teacher, tokens,", ", label, tokens,"),
    ("    teacher             open today's teaching chat beside the work\n", ""),
    // #3162 adds a native-only group.
    (",work,study,board,",",work,board,"),
    (", work, study, board,",", work, board,"),
    ("    study               practise interview questions\n",""),
    (",work,board,ladder,", ",work,ladder,"),
    (", work, board, ladder,", ", work, ladder,"),
    ("    board               messages for workers\n", ""),
    // Intentional difference #3160: remove chat, start and brief before replaying the measure change.
    (",start,chat,measure,", ",start,measure,"),
    (", start, chat, measure,", ", start, measure,"),
    ("    chat                check the current chat and save a short handover\n", ""),
    (",brief,start,measure,", ",brief,measure,"),
    (", brief, start, measure,", ", brief, measure,"),
    ("    start               print one worker launch and first message\n", ""),
    (",check,brief,measure,", ",check,measure,"),
    (", check, brief, measure,", ", check, measure,"),
    ("    brief               show the tracks and next steps for this /work chat\n", ""),
    // Intentional difference #3163: a native label action.
    (",rank,label,tokens,", ",rank,tokens,"),
    (", rank, label, tokens,", ", rank, tokens,"),
    ("    label               correct a work task label\n", ""),
    (",check,measure,rank,tokens,", ",check,measure,tokens,"),
    (", check, measure, rank, tokens,", ", check, measure, tokens,"),
    ("    rank                rank open tasks for the work plan\n", ""),
    (",check,measure,tokens,", ",check,tokens,"),
    (", check, measure, tokens,", ", check, tokens,"),
    ("    measure             measure the /work change plan from local evidence\n", ""),
];

/// Pages of commands that only the native program has.
pub const NEWER_PAGES: &[&str] = &[
    "study",
    "study next",
    "study answer",
    "study stats",
    "day budget",
    "day question due",
    "jobs levels-sign-in",
    "work measure",
    "work brief",
    "work start",
    "work chat",
    "board",
    "board add",
    "board next",
    "work rank",
    "work label",
    "work teacher",
];

/// A help page or usage error without the newer options and commands, as
/// Python recorded it.
pub fn before_newer_options(page: &str) -> String {
    NEWER_OPTIONS
        .iter()
        .fold(page.to_owned(), |page, (new, old)| page.replace(new, old))
}

/// [`before_newer_options`] for the text of the registry file, where a line
/// break is `\\n`.
pub fn before_newer_options_json(text: &str) -> String {
    let line = |text: &str| text.replace('\n', "\\n");
    NEWER_OPTIONS
        .iter()
        .fold(text.to_owned(), |text, (new, old)| {
            text.replace(&line(new), &line(old))
        })
}

/// Intentional difference #3166. The recorded day.start note predates chat checks.
pub fn before_loaded_stamp(text: &str) -> String {
    text.replace(
        ". Read start_tasks before the plan with --loaded-stamp. Use --go-on only after consent.",
        "",
    )
}

// Intentional Python difference #27. Restore only the exact changed wording
// for checks against historical parser, catalog and web registry recordings.
pub fn recorded_repair_help(text: &str) -> String {
    text.replace(" --review <preview code>", "").replace("repair Claude when launchd GITHUB_TOKEN is empty or differs from the gh login. Uses gh at connection time. Requires owner approval with --yes. Does not start the day", "repair only an empty launchd GITHUB_TOKEN connector in Claude settings; requires explicit owner approval with --yes; does not start the day")
        .replace("repair Claude when launchd GITHUB_TOKEN is empty or differs\n                 from the gh login. Uses gh at connection time. Requires\n                 owner approval with --yes. Does not start the day", "repair only an empty launchd GITHUB_TOKEN connector in Claude\n                 settings; requires explicit owner approval with --yes; does\n                 not start the day")
        .replace("fast-forwards clean checkouts. With --fix, use the gh login for Claude when launchd GITHUB_TOKEN is empty or differs from the gh login. This may replace intentionally narrower access. No GitHub token is saved.", "fast-forwards clean checkouts; with --fix, changes Claude GitHub connector authentication to a connection-time helper (no GitHub token is saved)")
        .replace("repair Claude when launchd GITHUB_TOKEN is empty or differs\\n                 from the gh login. Uses gh at connection time. Requires\\n                 owner approval with --yes. Does not start the day", "repair only an empty launchd GITHUB_TOKEN connector in Claude\\n                 settings; requires explicit owner approval with --yes; does\\n                 not start the day")
}

/// Intentional difference #3166. Only replay restores the two retired aliases.
pub fn restore_retired_work_aliases(text: &str) -> String {
    // Duplicate keys would hide a returned alias when a mask parses the JSON.
    if let Some((_, tail)) = text.split_once(r#""arguments": {"#) {
        let arguments = tail.split('}').next().unwrap_or_default();
        if arguments.contains(r#""setup":"#) || arguments.contains(r#""corporate":"#) {
            return text.to_owned();
        }
    }
    text.replace(
        r#""arguments": {"work": "work-day""#,
        r#""arguments": {"setup": "corporate-setup", "corporate": "corporate-setup", "work": "work-day""#,
    )
}

/// The recorded work-day contract is older than #50, which changed two phrases,
/// and `work session open` now also prints the goal contract (#40).
pub fn before_session_contract(text: &str) -> String {
    let text = restore_retired_work_aliases(text);
    let goal = careerbrew_sessions::sessions::GOAL_CONTRACT;
    let key = format!(", \"goal_contract\": {}", serde_json::json!(goal));
    // #35 added the default work scope sentence.
    let scope = " Work scope (`work_scope: own`): act only on issues and pull requests the user wrote or is assigned to, and draft only the reviews asked of them; show any other item and stop.";
    before_question_hours(&text).replace(goal, "")
        .replace("the batched ask (`careerbrew day question due`) holds every session's questions.", "the batched ask (`careerbrew day question recheck`) holds every session's questions.")
        .replace(&key, "")
        .replace(scope, "")
        .replace(
            "agent session `<emoji> <project>: <goal>`",
            "agent session `<emoji> <name>`",
        )
        .replace("<status and next step, then the Theory:, Metric:, Pivot:, Ambition:, Now: and Pivot reached: lines>", "<status and next step>")
}

/// #3160 changed the checkup command in the settings help shown by both
/// the CLI and the web API. Keep every other byte of the response.
pub fn recorded_config_help(text: &str) -> String {
    let hint = "this machine's repo health Dashboard on claude.ai: /work checkup refreshes it from `careerbrew report public` (empty: the next checkup creates one)";
    text.replace(hint, &hint.replace("/work checkup", "/careerbrew-checkup"))
}

/// Frozen plans predate the three explicit work parts. Match only their
/// exact JSON fields, so a different path, spelling or order still fails.
pub fn before_work_parts(text: &str) -> String {
    let text = recorded_config_help(text);
    text.replace(
        r#""<repo>/skills/careerbrew-work-day/parts/app.md""#,
        r#""<repo>/commands/careerbrew.md""#,
    )
    .replace(
        concat!(
            r#", {"track": "app", "why": "runs only when asked: `/work app`"}"#,
            r#", {"track": "checkup", "why": "runs only when asked: `/work checkup`"}"#,
            r#", {"track": "grind", "why": "runs only when asked: `/work grind`"}"#,
        ),
        "",
    )
    .replace(
        r#", "app": "app", "checkup": "checkup", "grind": "grind"}"#,
        "}",
    )
    .replace(
        "tracks: work-day, job-switch, indie, learn, plan, app, checkup, grind",
        "tracks: work-day, job-switch, indie, learn, plan",
    )
    .replace(
        "tracks: work-day, learn, app, checkup, grind",
        "tracks: work-day, learn",
    )
}

/// #3160: restore only the prompts in the frozen answers. Day run and
/// question list now share a summary but had different instructions.
pub fn before_question_hours(text: &str) -> String {
    let text = before_work_parts(text);
    let summary = if text.contains("why each step waits: careerbrew day run --json (steps[].why)") {
        " open; ask them once after the last step: careerbrew day question recheck"
    } else {
        " open; before the batched ask: careerbrew day question recheck"
    };
    text.replace(" open; asked at 09:00 and 16:00: careerbrew day question due", summary)
        .replace(" open from the work day; asked at 09:00 and 16:00: careerbrew day question due", " open from the work day; recheck them before you ask: careerbrew day question recheck")
        .replace(" recheck); asked at 09:00 or 16:00: careerbrew day question due", " recheck); ask it after the last step: careerbrew day question recheck")
        .replace("the main session asks it at 09:00 or 16:00 (careerbrew day question due)", "the main session asks it in the one batched ask (careerbrew day question recheck)")
        // Sealed fixtures mask either "question" or "session" before replay.
        .replace(" recheck); asked at 09:00 or 16:00: careerbrew day [REDACTED] due", " recheck); ask it after the last step: careerbrew day [REDACTED] recheck")
        .replace("the main session asks it at 09:00 or 16:00 (careerbrew day [REDACTED] due)", "the main session asks it in the one batched ask (careerbrew day [REDACTED] recheck)")
        .replace("the main [REDACTED] asks it at 09:00 or 16:00 (careerbrew day question due)", "the main [REDACTED] asks it in the one batched ask (careerbrew day question recheck)")
        .replace("Show only what `careerbrew day question due --json` lists (09:00 and 16:00; at once a leak, or a broken main after an hour). It rechecks the due ones and drops closed items.", "Ask them all once, after the last step: first run `careerbrew day question recheck --json`, which runs every recheck, drops the closed items, and lists the rest with their age.")
}

/// Intentional difference (#3189): one new line counts the saved checks that
/// wait for a yes on this machine. The recorded answers are older.
/// `question_trust.rs` tests the line itself.
#[allow(dead_code)]
pub fn before_saved_checks_line(text: &str) -> String {
    const LINE: &str = " saved check(s) wait for your yes on this machine: run careerbrew day question recheck at a terminal";
    text.split_inclusive('\n')
        .filter(|line| {
            let count = line.trim_end_matches('\n').strip_suffix(LINE);
            !count.is_some_and(|n| n.trim_start().parse::<u32>().is_ok())
        })
        .collect()
}

/// [`before_session_contract`] for every text of a played flow (#40).
#[allow(dead_code)]
pub fn flow_before_session_contract(seen: &mut serde_json::Value) {
    match seen {
        serde_json::Value::String(text) => *text = before_session_contract(text),
        serde_json::Value::Array(rows) => rows.iter_mut().for_each(flow_before_session_contract),
        serde_json::Value::Object(rows) => {
            rows.values_mut().for_each(flow_before_session_contract);
        }
        _ => {}
    }
}

/// As in port_home/deadline.rs, run the dispatcher in an isolated test
/// process. Linux may deny access to a finished child's I/O counters.
#[cfg(target_os = "linux")]
pub fn activity_child(args: &[&str]) {
    if !std::env::args().any(|arg| arg == "activity-read-child") {
        return;
    }
    let env = careerbrew_cli::Env {
        columns: None,
        stdout_is_terminal: false,
        caps: careerbrew_cli::events::Caps::from_env(|key| std::env::var(key).ok()),
    };
    let argv = args.iter().map(|arg| arg.to_string()).collect::<Vec<_>>();
    let bytes = || {
        std::fs::read_to_string("/proc/thread-self/io")
            .unwrap()
            .split_whitespace()
            .nth(1)
            .unwrap()
            .parse::<usize>()
            .unwrap()
    };
    let before = bytes();
    let result = careerbrew_cli::run(&argv, &env);
    let read = bytes() - before;
    assert_eq!(result.code, 0, "{}", result.stderr);
    let home = PathBuf::from(std::env::var_os("HOME").unwrap());
    std::fs::write(
        home.join("activity-read.txt"),
        format!("{read}\n{}", result.stdout),
    )
    .unwrap();
    std::process::exit(0);
}

/// Allow for settings and other small inputs, but never another log pass.
#[cfg(target_os = "linux")]
pub fn activity_reads(home: &Home, log: &str, passes: usize) -> String {
    let path = home.data.join("logs/events.jsonl");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, log).unwrap();
    let mut cmd = Command::new(std::env::current_exe().unwrap());
    base(&mut cmd, home);
    let name = std::thread::current();
    let status = cmd
        .args(["--exact", name.name().unwrap(), "activity-read-child"])
        .status()
        .unwrap();
    assert!(status.success());
    let result = std::fs::read_to_string(home.home.join("activity-read.txt")).unwrap();
    let (count, output) = result.split_once('\n').unwrap();
    let bytes = count.parse::<usize>().unwrap();
    let expected = passes * log.len();
    assert!(
        (expected..expected + log.len() / 2).contains(&bytes),
        "read {bytes} bytes, expected {expected} plus startup"
    );
    output.to_owned()
}

#[cfg(target_os = "linux")]
pub fn old_polls() -> String {
    format!(
        "{{\"event\":\"web.api\",\"ts\":\"2024-01-01T00:00:00Z\"}}{}\n",
        " ".repeat(1024)
    )
    .repeat(4096)
}

/// Restore the old 09:00 plan for a three-activity, 30-minute goal (#3337).
pub fn before_short_study(mut output: String) -> String {
    for (now, was) in [
        ("09:40", "09:45"),
        ("09:30", "09:35"),
        ("09:25", "09:30"),
        ("09:15", "09:20"),
        ("09:10", "09:15"),
    ] {
        assert!(output.contains(now), "{output}");
        output = output.replace(now, was);
    }
    output
}

pub fn checkup_architecture() -> (String, String) {
    let cpu = match std::env::consts::ARCH {
        "aarch64" if cfg!(target_os = "macos") => "arm64",
        arch => arch,
    };
    (
        format!("Rust architecture {cpu} on {cpu} hardware"),
        format!("venv architecture {cpu} on {cpu} hardware"),
    )
}

pub fn day_start_rows() -> [(String, &'static str); 4] {
    // Intentional difference (#2767). Match only the complete advisory in
    // terminal text, fresh JSON, reloaded JSON and the indented day file.
    // step_day_seeded checks the native response without these aliases.
    [
        (
            "  warn  python3 missing: Only Python practice exercises need Python 3.\n".into(),
            "  trap  python3 missing: python3 is missing: restore it on PATH or use the project's verified interpreter\n",
        ),
        (
            r#"{"check": "python3", "value": "missing", "ok": true, "status": "warn", "safe": "Only Python practice exercises need Python 3."}"#.into(),
            r#"{"check": "python3", "value": "missing", "ok": false, "status": "fail", "safe": "python3 is missing: restore it on PATH or use the project's verified interpreter"}"#,
        ),
        (
            r#"{"check": "python3", "ok": true, "safe": "Only Python practice exercises need Python 3.", "status": "warn", "value": "missing"}"#.into(),
            r#"{"check": "python3", "ok": false, "safe": "python3 is missing: restore it on PATH or use the project's verified interpreter", "status": "fail", "value": "missing"}"#,
        ),
        (
            r#"{
        "check": "python3",
        "ok": true,
        "safe": "Only Python practice exercises need Python 3.",
        "status": "warn",
        "value": "missing"
      }"#.into(),
            r#"{
        "check": "python3",
        "ok": false,
        "safe": "python3 is missing: restore it on PATH or use the project's verified interpreter",
        "status": "fail",
        "value": "missing"
      }"#,
        ),
    ]
}
