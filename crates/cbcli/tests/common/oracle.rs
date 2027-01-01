//! Recorded parity for opted-in step suites. Only the pinned recorder runs
//! the Python and console comparisons. Normal runs exercise the real CLI.
use super::common::{self, Home, Observed, Setup, Side};
use serde_json::{json, Value};
use std::{cell::Cell, fs, path::PathBuf, process::Command, sync::Mutex};

const PIN: &str = "58dc01c8a3fecd46336dd1c3c5a0012a3809b2b1";
// Recording always uses PIN. Replay may use a reviewed older tree while
// independent suites move to the current Python revision.
const REPLAY_PINS: &[&str] = &[
    PIN,
    "6c58d7660d6684f7ce342f915bd110d31774dfe4",
    "614c32cf6b710fb9f82a57d45dbce858ee287fd7",
    "b6665fb42587aa69a087f8030477b9df701f933d",
    "afb7e2521e34af5455be8ce4c67edbfc6a34fa6a",
    "520cb935125e3ed26f654a6f5978736f15a79c9d",
    "fcdc6b83870db7791602c9866eb8ec6fedec2421",
    "7a3aa98ffb12d28af038aab77113b62b2bfed486",
];
const ZONE: &str = "UTC";

fn accepts_revision(revision: &str, writing: bool) -> bool {
    if writing {
        revision == PIN
    } else {
        REPLAY_PINS.contains(&revision)
    }
}

#[test]
fn replay_accepts_only_reviewed_revisions() {
    assert!(accepts_revision(PIN, true));
    assert!(accepts_revision(PIN, false));
    assert!(!accepts_revision(
        "75c94762b77ba1e2d16a9cf10c5387bf71d2f06c",
        false
    ));
    assert!(!accepts_revision(&PIN[..9], false));
    assert!(!accepts_revision(&"0".repeat(40), false));
}

// Each test runs on a named thread. Only the recorder writes the suite file.
thread_local!(static CALL: Cell<usize> = const { Cell::new(0) });
static WRITE: Mutex<()> = Mutex::new(());

// The parent of oracle is the file suite, with or without a group above it.
fn suite() -> &'static str {
    module_path!().rsplit("::").nth(1).unwrap()
}

fn file() -> PathBuf {
    common::repo()
        .join("crates/cbcli/tests/common/oracle")
        .join(format!("{}.json", suite()))
}

pub fn recording() -> bool {
    std::env::var("CAREERBREW_STEP_RECORD").as_deref() == Ok(PIN)
}

fn read() -> Value {
    let suite: Value =
        serde_json::from_slice(&fs::read(file()).expect("recorded step suite")).unwrap();
    let revision = suite["revision"]
        .as_str()
        .expect("missing revision, record again");
    assert!(
        accepts_revision(revision, recording()),
        "unreviewed revision, record again"
    );
    suite
}

pub(super) fn record(key: &str, value: Value) {
    let _guard = WRITE.lock().unwrap();
    let mut suite = if file().exists() {
        read()
    } else {
        json!({"revision": PIN, "cases": {}})
    };
    let cases = suite["cases"].as_object_mut().unwrap();
    assert!(
        cases.insert(key.to_string(), value).is_none(),
        "duplicate case {key}"
    );
    fs::write(file(), serde_json::to_string_pretty(&suite).unwrap() + "\n").unwrap();
}

// Several suites plant additional files after setup. Read the snapshot
// restored before each command, even if the live tree already changed.
pub fn snapshot(
    root: &std::path::Path,
    key: &std::path::Path,
    normalize: impl Fn(&str) -> String,
    mask: fn(&str, String) -> String,
) -> Value {
    let mut files = std::collections::BTreeMap::new();
    if !root.try_exists().unwrap() {
        return json!({});
    }
    let mut pending = vec![root.to_owned()];
    while let Some(dir) = pending.pop() {
        for entry in fs::read_dir(dir).unwrap() {
            let entry = entry.unwrap();
            let path = entry.path();
            let kind = entry.file_type().unwrap();
            let name = normalize(path.strip_prefix(root).unwrap().to_str().unwrap());
            // Running setup can leave an empty logs folder after the harness
            // removes setup events. Only files and links are fixture inputs.
            if kind.is_dir() {
                pending.push(path);
                continue;
            }
            // Intentional difference #3: only Rust keeps the private links of
            // the public cards. `public_links` in the tutor crate checks them.
            if name == "tutor/public-links.json" {
                continue;
            }
            if name == common::SOURCE_COUNTS_FILE || name.ends_with(".careerbrew-test-owner") {
                continue;
            }
            let item = if kind.is_symlink() {
                json!([
                    "link",
                    normalize(fs::read_link(path).unwrap().to_str().unwrap())
                ])
            } else {
                assert!(kind.is_file());
                let raw = common::as_linux_git_config(&name, fs::read(path).unwrap());
                // Intentional difference (#3234). Omit only empty, regular
                // coordination files in both setup and signed release snapshots.
                if raw.is_empty() && common::PUBLICATION_LOCKS.contains(&name.as_str()) {
                    continue;
                }
                // Fresh synthetic keys and nonces change ciphertext. Preserve
                // the sealed flag, and hash malformed inputs as raw bytes.
                let plain =
                    if raw.starts_with(careerbrew_vault::MAGIC) || raw.starts_with(b"gAAAAA") {
                        fs::read_to_string(key)
                            .ok()
                            .and_then(|key| careerbrew_vault::open(Some(key.trim()), &raw).ok())
                    } else {
                        None
                    };
                let bytes = plain.as_deref().unwrap_or(&raw);
                let content = match std::str::from_utf8(bytes) {
                    Ok(text) if name == "changes/snapshot.json" => {
                        json!(mask(&name, normalize(&common::before_784_snapshot(text))))
                    }
                    Ok(text) if common::run_page_summary(&name) => {
                        json!(mask(&name, normalize(&common::without_source_counts(text))))
                    }
                    Ok(text) if name.starts_with("day/plan-") => {
                        // Generated setup plans also carry inferred names (#816).
                        json!(mask(&name, normalize(&common::before_816(&name, text))))
                    }
                    // Intentional difference (#1): the saved work day says its
                    // schema version and when it was written.
                    Ok(text) if name.contains("day/work-2") => {
                        json!(mask(&name, normalize(&common::before_schema(text))))
                    }
                    // Intentional difference (#3279): a complete search holds every
                    // result it names. The shared answer named 42 when it was signed.
                    Ok(text) if name == "api.github.com/search_issues.json" => {
                        let head = |total| {
                            format!("{{\"total_count\": {total}, \"items\": [\n {{\"id\": 9001,")
                        };
                        json!(mask(
                            &name,
                            normalize(&text.replacen(&head(2), &head(42), 1))
                        ))
                    }
                    Ok(text) => json!(mask(&name, normalize(text))),
                    Err(_) => json!(bytes),
                };
                json!(["file", plain.is_some(), digest(&content)])
            };
            assert!(
                files.insert(name, item).is_none(),
                "duplicate normalized path"
            );
        }
    }
    json!(files)
}

// Hash declared setup files and commands before any generated output can
// replace them. Include the effective environment after test overrides.
pub fn start(home: &Home, args: &[&str]) -> String {
    start_with(home, args, |_, text| text)
}

// Only generated state can contain variable timing fields. Always sign
// the original setup, including any declared clock values, verbatim.
pub fn start_with(home: &Home, args: &[&str], mask: fn(&str, String) -> String) -> String {
    let mut cmd = Command::new(common::BIN);
    common::base(&mut cmd, home);
    let tools =
        std::env::var("CAREERBREW_TEST_TOOL_PATH").unwrap_or_else(|_| "/usr/bin:/bin".into());
    let root = common::repo();
    let normalize = |value: &str| {
        common::portable(value.to_owned(), &home.aliases)
            .replace(home._dir.path().to_str().unwrap(), "<root>")
            .replace(root.to_str().unwrap(), "<repo>")
    };
    // Only the recording launcher uses these variables. The native
    // checkout override is part of the signature on both sides.
    let env: Vec<_> = cmd
        .get_envs()
        .filter(|(key, _)| {
            !matches!(key.to_str(), Some("BUILD_ROOT" | "STEP_BIN" | "STEP_EXEC"))
                && *key != common::MODEL_SERVERS
                && !home.unrecorded.iter().any(|name| *key == *name)
        })
        // The model guard is no input of a case: a value without it is.
        .filter_map(|(key, value)| {
            let value = value.unwrap().to_str().unwrap();
            let value = if key == "PYTHONPATH" {
                value
                    .strip_prefix(&common::model_guard())?
                    .strip_prefix(':')?
            } else {
                value
            };
            Some((key, value))
        })
        .map(|(key, value)| {
            let value = if key == "PATH" {
                value.replace(&tools, "<tools>")
            } else {
                value.into()
            };
            (key.to_str().unwrap(), normalize(&value))
        })
        .collect();
    let snap = home._dir.path().join("snap");
    let live = home.home.parent().unwrap();
    let data = snap.join(home.data.strip_prefix(live).unwrap());
    let key = snap.join(std::path::Path::new(&home.key).strip_prefix(live).unwrap());
    let files = snapshot(&data, &key, normalize, mask);
    let mut inputs = json!([
        normalize(&home.fixture),
        files,
        env,
        portable_args(home, args)
    ]);
    let tools = home._dir.path().join("fake-bin");
    if tools.try_exists().unwrap() {
        use std::os::unix::fs::PermissionsExt;
        let mut scripts = std::collections::BTreeMap::new();
        for entry in fs::read_dir(tools).unwrap() {
            let entry = entry.unwrap();
            assert!(entry.file_type().unwrap().is_file());
            let mode = entry.metadata().unwrap().permissions().mode() & 0o777;
            let mut text = normalize(&fs::read_to_string(entry.path()).unwrap());
            // #3134: these fake checkouts have no ignored files. Both Git
            // invocations use the same case body. Sign that body unchanged
            // with the original spelling of its pattern for Python replay.
            if entry.file_name() == "git" {
                text = text.replace(
                    r#""merge --ff-only --quiet @{u}"|"merge --ff-only --no-overwrite-ignore --quiet @{u}")"#,
                    r#""merge --ff-only --quiet @{u}")"#,
                );
            }
            // Intentional difference (#3349). The successful measure fixture
            // names its passing test for the shared replay check.
            if entry.file_name() == "py" && text.contains("parent-of-gggg") {
                text = text.replace(
                    "echo 'PASSED tests/test_a.py::test_x'; echo '1 passed'",
                    "echo '1 passed'",
                );
            }
            // A Mac on Apple silicon answers 1 and Linux records 0. Both mean that the
            // hardware matches the program (`checkup_fixture`).
            if cfg!(target_os = "macos")
                && entry.file_name() == "sysctl"
                && text == "#!/bin/sh\necho 1\n"
            {
                text = "#!/bin/sh\necho 0\n".to_owned();
            }
            scripts.insert(entry.file_name().into_string().unwrap(), (mode, text));
        }
        inputs.as_array_mut().unwrap().push(json!(scripts));
    }
    if !home.oracle_inputs.is_empty() {
        use std::os::unix::fs::PermissionsExt;

        let key = snap.join("home/backup.key");
        let mut files = std::collections::BTreeMap::new();
        for path in &home.oracle_inputs {
            let name = normalize(path.to_str().unwrap());
            let entry = match fs::symlink_metadata(path) {
                Ok(metadata) if metadata.is_dir() => {
                    json!(["directory", snapshot(path, &key, normalize, mask)])
                }
                Ok(metadata) if metadata.is_symlink() => {
                    json!([
                        "link",
                        normalize(fs::read_link(path).unwrap().to_str().unwrap())
                    ])
                }
                Ok(metadata) => {
                    assert!(metadata.is_file());
                    let bytes = fs::read(path).unwrap();
                    let content = match std::str::from_utf8(&bytes) {
                        Ok(text) => json!(mask(&name, normalize(text))),
                        Err(_) => json!(bytes),
                    };
                    json!([
                        "file",
                        metadata.permissions().mode() & 0o777,
                        digest(&content)
                    ])
                }
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => json!(["missing"]),
                Err(error) => panic!("cannot read synthetic fixture {name}: {error}"),
            };
            files.insert(name, entry);
        }
        inputs.as_array_mut().unwrap().push(json!(files));
    }
    note_start(&inputs);
    digest(&inputs)
}

fn digest(inputs: &Value) -> String {
    careerbrew_day::sha256_hex(&inputs.to_string())
}

// What this test signed, one line for each input. Each test runs on its own thread.
thread_local!(static SIGNED: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) });

/// Keeps each input under its name with a short hash, never its value (#2485).
fn note(name: &str, value: &Value) {
    let line = format!("  {name} {}", &digest(value)[..12]);
    SIGNED.with_borrow_mut(|lines| lines.push(line));
}

/// The parts of one `start`: the fixture, each data file, each variable, the arguments and
/// each tool script or outside file.
fn note_start(inputs: &Value) {
    // The list is of one signing: the last one is the one a case checks.
    SIGNED.with_borrow_mut(Vec::clear);
    for (at, part) in inputs.as_array().into_iter().flatten().enumerate() {
        match (at, part) {
            (0, _) => note("fixture", part),
            (2, Value::Array(env)) => {
                for pair in env {
                    note(
                        &format!("env {}", pair[0].as_str().unwrap_or("?")),
                        &pair[1],
                    );
                }
            }
            (3, _) => note("args", part),
            (_, Value::Object(files)) => {
                for (name, file) in files {
                    note(&format!("file {name}"), file);
                }
            }
            _ => note("input", part),
        }
    }
}

#[test]
fn the_list_of_signed_inputs_prints_no_value() {
    note("an input of an earlier signing", &json!("zebrafinch"));
    note_start(&json!([
        "fixture zebrafinch",
        {"saved.yaml": ["file", false, "zebrafinch"]},
        [["SYNTHETIC_TOKEN", "zebrafinch"]],
        ["zebrafinch"],
        {"tool": [493, "echo zebrafinch"]},
        "zebrafinch"
    ]));
    let text = SIGNED.with_borrow(|lines| lines.join("\n"));
    assert!(!text.contains("zebrafinch"), "{text}");
    assert!(!text.contains("earlier"), "{text}");
    let names = [
        "fixture ",
        "file saved.yaml ",
        "env SYNTHETIC_TOKEN ",
        "args ",
        "file tool ",
        "input ",
    ];
    for name in names {
        assert!(text.contains(name), "{name}: {text}");
    }
}

fn check_start(case: &Value, start: &str, key: &str) {
    if case["start"] != start {
        eprintln!("{key}: the signed inputs of this run, by name and short hash:");
        SIGNED.with_borrow(|lines| lines.iter().for_each(|line| eprintln!("{line}")));
    }
    assert_eq!(case["start"], start, "{key}: stale inputs, record again");
}

// A full replay records consumed keys. Filtered cargo tests need only
// their own cases, so the suite runner owns the final completeness check.
/// A recorded case that a test no longer compares. It still counts as used.
#[allow(dead_code)]
pub fn retired(key: &str) {
    assert!(read()["cases"][key].is_object(), "{key}: no such case");
    mark_used(key);
}

fn mark_used(key: &str) {
    if let Some(path) = std::env::var_os("CB_REPLAY_USED") {
        use std::io::Write;
        let mut log = fs::OpenOptions::new().append(true).open(path).unwrap();
        log.lock().unwrap();
        writeln!(log, "{}", serde_json::to_string(key).unwrap()).unwrap();
    }
}

/// #817 reuses the recorded no-carry control for the same Monday.
#[allow(dead_code)]
pub fn recorded_case(label: &str, args: &[&str]) -> Value {
    read()["cases"]
        .as_object()
        .unwrap()
        .values()
        .find(|case| case["label"] == label && case["args"] == json!(args))
        .unwrap()
        .clone()
}

/// #816: these synthetic tasks were untagged. Supply the exact expected
/// name in the recorded output, keeping the original recordings intact.
fn named_gaps(value: &mut Value) {
    match value {
        Value::Array(rows) => rows.iter_mut().for_each(named_gaps),
        Value::Object(map) => map.values_mut().for_each(named_gaps),
        Value::String(text) if text.contains("closes promotion gap ;") => {
            let suite = suite();
            let first = text.lines().next().unwrap_or_default();
            *text = text
                .split_inclusive('\n')
                .map(|line| {
                    let task = if line.starts_with("why:") {
                        first
                    } else {
                        line
                    };
                    let gap = match suite {
                        "step_day_plan_tasks" if task.contains("t001") => "quality",
                        "step_day_plan_tasks" => "collaboration",
                        "step_rust28c" | "rows_2088_component_answers" => "quality",
                        "step_rust28c_calendar"
                        | "step_rust28c_focus"
                        | "step_rust28c_study"
                        | "step_rust28c_gates" => {
                            if task.contains("t002") {
                                "design"
                            } else if task.contains("t003") {
                                "collaboration"
                            } else if task.contains("t004") {
                                "impact"
                            } else {
                                "delivery"
                            }
                        }
                        "step_day_rows" | "step_rust29f_used" => "delivery",
                        _ => return line.to_owned(),
                    };
                    line.replace(
                        "closes promotion gap ;",
                        &format!("closes promotion gap {gap};"),
                    )
                })
                .collect();
        }
        _ => {}
    }
}

fn lookup(key: &str, start: &str) -> Value {
    let mut records = read();
    let case = records["cases"]
        .get_mut(key)
        .unwrap_or_else(|| panic!("missing {key}, record again"));
    check_start(case, start, key);
    mark_used(key);
    // Intentional difference (#1783): Python predates forecast practice.
    // Require the coach before the drill in the recorded search plans.
    if matches!(suite(), "step_rust28c" | "step_rust29o")
        && case["args"] == json!(["day", "run", "--json"])
    {
        if let Value::String(text) = &mut case["python"]["stdout"] {
            *text = text
                .replace(
                    "$(careerbrew where)/skills/careerbrew-interview-drill/SKILL.md",
                    r#"$(careerbrew where)/skills/careerbrew-study-coach/SKILL.md", "$(careerbrew where)/skills/careerbrew-interview-drill/SKILL.md"#,
                )
                .replace("a drill or card review, which careerbrew times itself", "one forecast question, a card review or a full drill, which careerbrew times itself");
        }
    }
    // #815: the evening meeting no longer extends the workday.
    if suite() == "step_rust15" && case["label"] == "used plan and end" {
        if let Some(text) = case["python"]["stdout"].as_str() {
            case["python"]["stdout"] = json!(text.replace("(540 min free)", "(450 min free)"));
        }
    }
    // Intentional difference #3342: work focus used to log the error
    // without printing a repair. Keep the rest of each answer byte exact.
    if case["args"] == json!(["work", "focus"]) {
        let repair = match case["label"].as_str() {
            Some("outlook-expired work focus") =>
                "Calendar Outlook could not be read. Run `careerbrew connect outlook` in your terminal.",
            Some("outlook-server-error work focus" | "outlook-offline work focus"
                | "outlook-locked-keychain work focus" | "calendar token") =>
                "Calendar graph could not be read. Run `careerbrew data edit day/calendars.yaml` in your terminal.",
            Some("unknown-rule" | "missing-to" | "missing-start" | "link words focus"
                | "owner-false" | "calendar-missing" | "calendar-two" | "calendar-link"
                | "calendar-reference" | "calendar-week-ahead")
                if case["python"]["events"].to_string().contains("calendar.error") =>
                "Calendar ics could not be read. Run `careerbrew data edit day/calendars.yaml` in your terminal.",
            _ => "",
        };
        if !repair.is_empty() {
            let text = case["python"]["stdout"].as_str().unwrap();
            case["python"]["stdout"] = json!(format!("{text}{repair}\n"));
        }
    }
    if let Some(stdout) = case.pointer_mut("/python/stdout") {
        named_gaps(stdout);
        if let Value::String(text) = stdout {
            *text = common::mail_summary(text);
        }
    }
    if matches!(
        suite(),
        "rows_2088_component_answers" | "step_day_plan_tasks"
    ) {
        if let Some(answer) = case.get_mut("answer") {
            named_gaps(answer);
        }
    }
    case.take()
}

/// A file that a test makes outside the data folder is an input too: this adds
/// it to what `start` signs.
#[allow(dead_code)]
pub fn sign_files(home: &mut Home, files: &[&str]) {
    for name in files {
        let text = fs::read_to_string(home._dir.path().join(name)).unwrap();
        let text = common::portable(text, &home.aliases);
        home.fixture += &format!("\n{name} {}", digest(&json!(text)));
    }
}

/// Auxiliary probes must supply their own inputs, including the command
/// and its starting home if applicable. Never publish raw fixture data.
pub fn answer(key: &str, inputs: impl Into<Value>, probe: impl FnOnce() -> Value) -> Value {
    let start = digest(&inputs.into());
    if recording() {
        let value = probe();
        record(key, json!({"start":start,"answer":value}));
        return value;
    }
    lookup(key, &start)["answer"].take()
}

/// Record a reference observation from an already prepared live home. The
/// caller signs any files it changed after restoring the initial snapshot.
#[allow(dead_code)]
pub fn reference_current(home: &Home, args: &[&str], input: Value) -> Observed {
    observed(reference(input, |side| {
        result(&common::observe_current(home, args, &side))
    }))
}

/// Only a hosted recording executes the reference side.
#[allow(dead_code)]
pub fn reference(input: Value, probe: impl FnOnce(Side) -> Value) -> Value {
    answer(&next_case(), input, || probe(Side::Python))
}

/// The pinned console must agree before its direct reference is saved.
#[allow(dead_code)]
pub fn reference_dispatch(input: Value, probe: impl Fn(Side) -> Value) -> Value {
    reference(input, |side| {
        let expected = probe(side);
        assert_eq!(probe(Side::Console), expected);
        expected
    })
}
pub fn setup_command(home: &Home, args: &[&str]) -> Command {
    if recording() {
        let mut cmd = common::python(home, args);
        cmd.env("CAREERBREW_NATIVE", "off");
        return cmd;
    }
    let mut cmd = Command::new(common::BIN);
    common::base(&mut cmd, home);
    cmd.args(args);
    if args.first() == Some(&"start") {
        cmd.env("CAREERBREW_NOTIFY", "off");
    }
    cmd
}

#[allow(dead_code)]
pub fn checkup_fixture(h: &mut Home) {
    common::synthetic_index(h);
    // macOS probes sysctl even for a matching CPU. Exercise the same
    // successful architecture check as Linux with a restricted tool path.
    let probe = if cfg!(target_arch = "aarch64") {
        "echo 1"
    } else {
        "echo 0"
    };
    common::fake_tools(h, &[("sysctl", probe)]);
    let cpu = match std::env::consts::ARCH {
        "aarch64" if cfg!(target_os = "macos") => "arm64",
        arch => arch,
    };
    // Intentional difference: checkup now names the Rust binary. Only
    // normalize a matching CPU pair to the recorded label.
    h.aliases.push((
        format!("Rust architecture {cpu} on {cpu} hardware"),
        "venv architecture on matching hardware",
    ));
    h.aliases.push((
        format!("venv architecture {cpu} on {cpu} hardware"),
        "venv architecture on matching hardware",
    ));
}

/// A clock pin without an offset takes the machine's zone. The answers
/// must not depend on where they were recorded. A test that builds its home
/// without `prepare_setup` calls this: it may run alone in its process.
#[allow(dead_code)]
pub fn pin_zone() {
    std::env::set_var("CAREERBREW_TEST_ZONE", ZONE);
}

#[allow(dead_code)]
pub fn prepare_setup(setup: &Setup) -> Home {
    pin_zone();
    isolated_setup(setup)
}

thread_local!(static STAND_IN: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) });

/// `prepare_setup` that leaves the process variables alone, for the self-tests: they run
/// inside every suite, beside its cases.
fn isolated_setup(setup: &Setup) -> Home {
    // Sealed plugin locks contain the canonical home path. Its length
    // changes ciphertext size. Keep the same path length on Linux and
    // macOS (where /tmp is a symlink), with a fresh random name per case.
    let root = fs::canonicalize("/tmp").unwrap();
    let random = 32usize.checked_sub(root.as_os_str().len()).unwrap();
    assert!(random >= 12);
    let dir = tempfile::Builder::new()
        .prefix("step-")
        .rand_bytes(random)
        .tempdir_in(root)
        .unwrap();
    setup_in(setup, dir)
}

/// Python ran each saved recheck command. Native runs only one that this machine
/// saved (#143), so the commands in a setup's own files count as saved here.
fn trust_planted_rechecks(home: &Home, files: &[(&str, &str)]) {
    fn commands(value: &Value, out: &mut Vec<String>) {
        match value {
            Value::Object(fields) => {
                if let Some(command) = fields.get("recheck").and_then(Value::as_str) {
                    out.push(command.to_owned());
                }
                fields.values().for_each(|value| commands(value, out));
            }
            Value::Array(items) => items.iter().for_each(|value| commands(value, out)),
            _ => {}
        }
    }
    let state = home.home.join(".local/state");
    for (_, text) in files.iter().filter(|(path, _)| path.ends_with(".json")) {
        let mut found = Vec::new();
        if let Ok(value) = serde_json::from_str(text) {
            commands(&value, &mut found);
        }
        for command in found {
            careerbrew_workday::questions::trust_in(&state, &home.data, &command).unwrap();
        }
    }
}

pub fn setup_in(setup: &Setup, dir: tempfile::TempDir) -> Home {
    let mut home = common::prepare_step(setup, dir, |home, scenario| {
        if recording() {
            common::python_setup(home, scenario);
        }
        trust_planted_rechecks(home, scenario.files);
        for args in scenario.cli {
            // A source under the synthetic home falls to the native install.
            if let Some(source) = match **args {
                ["plugin", "add", source] if !source.starts_with('~') => Some(source),
                _ => None,
            } {
                // Python stores an absolute checkout path. Keep the installed
                // synthetic lock portable and reuse the original fixture tree.
                let lock = home.data.join("plugins.lock.json");
                let key = format!("plugin/{}", scenario.id);
                // A sealed lock differs in each run, so the record holds
                // its text.
                let keys = |create| {
                    careerbrew_vault::synthetic::key_for_data(
                        &home.data,
                        std::path::Path::new(&home.key),
                        create,
                    )
                };
                let store = careerbrew_vault::store::Store::new(&home.data, true, &keys);
                let saved = answer(&key, start(home, args), || {
                    let sealed = fs::read(&lock)
                        .unwrap()
                        .starts_with(careerbrew_vault::MAGIC);
                    let contents = store
                        .read_text(&lock, None, false)
                        .unwrap()
                        .unwrap()
                        .replace(common::repo().to_str().unwrap(), "<repo>");
                    if sealed {
                        let root = common::repo().as_os_str().len();
                        return json!({ "sealed": contents, "root": root });
                    }
                    fs::write(&lock, &contents).unwrap();
                    json!(contents)
                });
                if !recording() {
                    let sealed = saved["sealed"].as_str();
                    let contents = sealed.unwrap_or_else(|| saved.as_str().unwrap());
                    let manifest: Value = serde_json::from_str(contents).unwrap();
                    let plugins = manifest["plugins"].as_object().unwrap();
                    assert_eq!(plugins.len(), 1, "expected one synthetic plugin");
                    let name = plugins.keys().next().unwrap();
                    assert_eq!(
                        std::path::Path::new(name).file_name().unwrap(),
                        name.as_str()
                    );
                    if sealed.is_some() {
                        // The size of the sealed file follows the length of
                        // the recording checkout path. Keep that length.
                        let length = saved["root"].as_u64().unwrap() as usize;
                        let checkout = format!("/{}", "r".repeat(length - 1));
                        STAND_IN.set(Some(checkout.clone()));
                        store
                            .write_text(&lock, &contents.replace("<repo>", &checkout))
                            .unwrap();
                    } else {
                        fs::write(&lock, contents).unwrap();
                    }
                    let dir = home.data.join("plugins");
                    fs::create_dir_all(&dir).unwrap();
                    common::copy_tree(&common::repo().join(source), &dir.join(name));
                }
            } else if let ["config", "set", "serve_port", port] = **args {
                assert!(home.data.join(".plaintext").exists());
                let path = home.data.join("settings.yaml");
                let saved = answer(
                    &format!("settings/{}", scenario.id),
                    home.fixture.replace(port, "<port>"),
                    || {
                        let text = fs::read_to_string(&path).unwrap();
                        assert!(text.contains(&format!("serve_port: {port}")));
                        json!(text.replace(&format!("serve_port: {port}"), "serve_port: <port>"))
                    },
                );
                if !recording() {
                    fs::write(path, saved.as_str().unwrap().replace("<port>", port)).unwrap();
                    fs::write(home.data.join(".settings.yaml.lock"), "").unwrap();
                }
            } else if *args == ["config", "set", "web_server", "native"]
                && scenario
                    .cli
                    .iter()
                    .any(|cmd| cmd.starts_with(&["config", "set", "serve_port"]))
            {
                // The port fixture already saved the final settings after both commands.
                let settings = fs::read_to_string(home.data.join("settings.yaml")).unwrap();
                assert!(
                    settings.lines().any(|line| line == "web_server: native"),
                    "stale web server setup, record again"
                );
            } else if *args == ["day", "question", "recheck"] {
                assert!(home.data.join(".plaintext").exists());
                let key = format!("files/{}/{}", scenario.id, next_case());
                let saved = answer(&key, start(home, args), || {
                    let mut files = std::collections::BTreeMap::new();
                    for entry in fs::read_dir(home.data.join("day")).unwrap() {
                        let entry = entry.unwrap();
                        let name = entry.file_name().into_string().unwrap();
                        let text = fs::read_to_string(entry.path()).unwrap();
                        files.insert(name, common::portable(text, &home.aliases));
                    }
                    json!(files)
                });
                if !recording() {
                    for (name, text) in saved.as_object().unwrap() {
                        fs::write(home.data.join("day").join(name), text.as_str().unwrap())
                            .unwrap();
                    }
                }
            } else if !recording() {
                if *args == ["data", "encrypt"] {
                    let keys = |create| {
                        careerbrew_vault::synthetic::key_for_data(
                            &home.data,
                            std::path::Path::new(&home.key),
                            create,
                        )
                    };
                    let store = careerbrew_vault::store::Store::new(&home.data, true, &keys);
                    careerbrew_vault::bulk::encrypt_all(&store).unwrap();
                    continue;
                }
                if *args == ["machine", "set", "corporate"] {
                    let keys = |create| {
                        careerbrew_vault::synthetic::key_for_data(
                            &home.data,
                            std::path::Path::new(&home.key),
                            create,
                        )
                    };
                    careerbrew_vault::store::Store::new(&home.data, true, &keys)
                        .write_text(
                            &home.data.join("machine.yaml"),
                            "role: corporate\nlabel: corporate\n",
                        )
                        .unwrap();
                    continue;
                }
                // Build the synthetic plugin first, then supply the profile
                // and terms to the readiness command being tested.
                let mut inputs = Vec::new();
                if args.starts_with(&["plugin", "new"]) {
                    for rel in ["profile.yaml", "sensitive-terms.txt"] {
                        let target = home.data.join(rel);
                        if target.exists() {
                            let saved = home._dir.path().join(rel);
                            fs::rename(&target, &saved).unwrap();
                            inputs.push((saved, target));
                        }
                    }
                }
                // Intentional difference (#3140). Keep the recorded setup
                // for later commands when native creation adds an empty lock.
                let lock = home.data.join(".settings.yaml.lock");
                let new_lock = args.starts_with(&["plugin", "new"]) && !lock.exists();
                let output = setup_command(home, args).output().unwrap();
                if new_lock && lock.exists() {
                    assert!(fs::read(&lock).unwrap().is_empty());
                    fs::remove_file(lock).unwrap();
                }
                for (saved, target) in inputs {
                    fs::rename(saved, target).unwrap();
                }
                assert!(
                    output.status.success(),
                    "{}: native setup {args:?}: {output:?}",
                    scenario.id
                );
            }
        }
    });
    // A sealed lock of a replay names a stand-in for the recording checkout.
    if let Some(path) = STAND_IN.take() {
        home.aliases.push((path, "<repo>"));
    }
    // Match the synthetic home before its parent. No recorded argument
    // or output should look like a real user's home directory.
    home.aliases
        .push((home.home.display().to_string(), "<home>"));
    home.aliases
        .push((home._dir.path().display().to_string(), "<root>"));
    // Intentional difference (#2767). Match only the complete advisory in
    // terminal text, fresh JSON, reloaded JSON and the indented day file.
    // step_day_seeded checks the native response without these aliases.
    home.aliases.extend([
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
    ]);
    home
}

// Recorded answers are older than US-133: drop the `day run --json` key a home
// without a `grow` goal prints, the two new pass-through words, and the
// `growth_share_max` setting (its `config show` line and its name in the list).
fn before_us133(stdout: &str) -> String {
    const GROWTH: &str = r#", "growth": {"goal": null, "suggest": "careerbrew goals set \"Grow into AI engineering\" --kind grow --topics \"ai engineering\" --minutes 30", "lane": null}"#;
    stdout
        .replace(GROWTH, "")
        .replace(r#""review", "teach", "lesson"]"#, r#""review"]"#)
        .replace("growth_share_max, ", "")
        .split_inclusive('\n')
        .filter(|line| !line.starts_with("growth_share_max "))
        .collect()
}

#[test]
fn recorded_answers_drop_only_what_us133_added() {
    let now = "a 1\ngrowth_share_max   50  default\nwork_claim_minutes 30\nkeys: x, growth_share_max, y\n";
    assert_eq!(
        before_us133(now),
        "a 1\nwork_claim_minutes 30\nkeys: x, y\n"
    );
}

// Recorded answers are older than #1952, which left the Rust server as the
// only one: its `web_server` default, help line and allowed values changed.
fn before_1952(stdout: &str) -> String {
    const ROW: &str = "web_server         ";
    const NOW: &str = "which program serves the web app: native, the only one (a saved `python` value is ignored)";
    const THEN: &str = "which program serves the web app: python (the default) or native (the opt-in rust-25 front, which passes views it has not ported to Python)";
    // A home whose sensitive terms hold "default" redacts it in the help too.
    let then = if stdout.contains("[REDACTED].yaml") {
        THEN.replace("default", "[REDACTED]")
    } else {
        THEN.to_owned()
    };
    stdout
        .replace(NOW, &then)
        .replace(
            &format!("{ROW}native                   default "),
            &format!("{ROW}python                   default "),
        )
        .replace(
            "web_server: use one of native\n",
            "web_server: use one of python, native\n",
        )
}

#[test]
fn recorded_answers_map_only_the_web_server_row() {
    let row = "web_server         native                   default        x\n";
    assert_eq!(
        before_1952(row),
        "web_server         python                   default        x\n"
    );
    let saved = "web_server         native                   settings.yaml  x\n";
    assert_eq!(before_1952(saved), saved);
}

/// Only answers of an older pin predate US-133. A current one is compared whole.
fn older_than_us133() -> bool {
    static OLDER: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    !recording() && *OLDER.get_or_init(|| file().exists() && read()["revision"] != PIN)
}

pub fn result(observed: &Observed) -> Value {
    // The new-user help includes the public feedback destination. Compare
    // the exact bytes without duplicating an account name in each record.
    let stdout = if observed.stdout.contains("gh issue create -R ") {
        json!({"sha256": careerbrew_day::sha256_hex(&observed.stdout)})
    } else {
        let stdout = if older_than_us133() {
            before_us133(&observed.stdout)
        } else {
            observed.stdout.clone()
        };
        // Intentional difference (#3161): only the growth lane's two commands changed.
        let stdout = stdout.replace(
            r#""start": "careerbrew work teacher", "finish": "careerbrew work teacher --session <id> --grade <confirmed|not-yet>""#,
            r#""start": "careerbrew teach next --json", "finish": "careerbrew teach complete <step-id>""#,
        );
        let stdout = common::before_command_labels(&stdout);
        json!(common::before_session_contract(&before_1952(&stdout)))
    };
    json!({"code": observed.code, "stdout": stdout, "files": observed.files, "events": observed.events})
}

pub fn compare(case: &Value, native: &Observed, must_serve: bool, label: &str) -> bool {
    compare_dispatch(
        case,
        native,
        if must_serve {
            Dispatch::Serve
        } else {
            Dispatch::Either
        },
        label,
    )
}

#[derive(PartialEq)]
enum Dispatch {
    Serve,
    Either,
    Refuse,
}

/// Intentional difference (#3063): these commands now change their file under
/// its lock, so they leave one empty lock file beside it. Drop that one row,
/// and only when the record lacks it.
pub(super) fn without_new_lock(args: &Value, recorded: &Value, mut native: Value) -> Value {
    let args: Vec<&str> = args
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    let sibling = |file: &str| {
        let lock = careerbrew_vault::lock::lock_path(std::path::Path::new(file));
        lock.to_str().unwrap().to_owned()
    };
    let locks = match args[..] {
        ["career", "gain", "add" | "judge", ..] => vec![sibling("career/gains.jsonl")],
        ["work", "feed", "mark", ..] => vec![sibling("work/evidence.jsonl")],
        // #3298: setup saves the profile under the lock of `data set`.
        ["machine", "new-user", ..] => {
            vec![sibling("settings.yaml"), ".profile-set.lock".to_owned()]
        }
        ["plugin", "new", ..] => vec![sibling("settings.yaml")],
        ["data", "edit", file] => vec![sibling(file)],
        // #3142: a sync import saves the settings under their lock.
        ["sync", "import", ..] => vec![sibling("settings.yaml")],
        // #3142: the import saves the work notes, job log and profile under
        // the locks their other writers take.
        ["import", "notion", ref rest @ ..] if !rest.contains(&"--check") => {
            vec![
                sibling("work/evidence.jsonl"),
                sibling("jobs/applications.jsonl"),
                ".profile-set.lock".to_owned(),
            ]
        }
        _ => return native,
    };
    for lock in locks {
        let empty = common::file_line(&lock, b"");
        let has = |files: &Value| {
            let files = files["files"].as_array();
            files.is_some_and(|files| files.iter().any(|row| *row == empty))
        };
        if has(&native) && !has(recorded) {
            native["files"]
                .as_array_mut()
                .unwrap()
                .retain(|row| *row != empty);
        }
    }
    native
}

/// Intentional difference (#3332): a pull saves the sources it could not
/// read, so a later view can name them. Drop that one file row, and only
/// when the record lacks the file.
fn without_source_errors(recorded: &Value, mut native: Value) -> Value {
    let saved = |row: &Value| {
        row.as_str()
            .is_some_and(|row| row.starts_with("work/feed/source-errors.json "))
    };
    let recorded = recorded["files"].as_array();
    if !recorded.is_some_and(|files| files.iter().any(saved)) {
        if let Some(files) = native["files"].as_array_mut() {
            files.retain(|row| !saved(row));
        }
    }
    native
}

/// Intentional difference (#3188): the `verify` error names a command that
/// exists. The recorded answers name `careerbrew feed check`, which does not.
fn with_recorded_example(mut native: Value) -> Value {
    if let Some(text) = native["stdout"].as_str() {
        let now = "`verify` must be a command, such as `careerbrew checkup`";
        if text.contains(now) {
            native["stdout"] = json!(text.replace(now, &now.replace("checkup", "feed check")));
        }
    }
    native
}

/// Intentional difference (#3189): see [`common::before_saved_checks_line`].
fn before_saved_checks(mut native: Value) -> Value {
    if let Some(text) = native["stdout"].as_str() {
        native["stdout"] = json!(common::before_saved_checks_line(text));
    }
    native
}

/// Intentional difference (#3253): a private word of two characters counts.
/// The made-up list of `step_rust29a` holds `ok`, so its status line hides it.
fn before_short_terms(mut native: Value) -> Value {
    if let Some(text) = native["stdout"].as_str() {
        let was = text.replace("\nwork-collect: [REDACTED]: ", "\nwork-collect: ok: ");
        native["stdout"] = json!(was);
    }
    native
}

/// Intentional difference (#3309): `learn concepts --check` refuses a file
/// with no `concepts:` list, as the import does. The record passes it.
fn before_unlisted_concepts(recorded: &Value, mut native: Value) -> Value {
    let refused = "  the file has no `concepts:` list\nconcepts check: 1 problem(s)\n";
    let passed = "concepts check: pass\n";
    if native["stdout"] != refused || native["code"] != 1 || recorded["stdout"] != passed {
        return native;
    }
    native["stdout"] = json!(passed);
    native["code"] = json!(0);
    for event in native["events"].as_array_mut().into_iter().flatten() {
        if let Some(text) = event.as_str() {
            *event = json!(text.replace(r#"status": "fail""#, r#"status": "ok""#));
        }
    }
    native
}

fn compare_dispatch(case: &Value, native: &Observed, expectation: Dispatch, label: &str) -> bool {
    let served = native.code != Some(64);
    let was_served = case["served"].as_bool().expect("recorded dispatch");
    if expectation == Dispatch::Refuse {
        assert!(!was_served && !served, "{label}: must refuse");
    }
    assert!(!was_served || served, "{label}: native coverage regressed");
    if served {
        let known = before_unlisted_concepts(&case["python"], result(native));
        let known = without_source_errors(&case["python"], known);
        assert_eq!(
            case["python"],
            before_short_terms(before_saved_checks(with_recorded_example(
                without_new_lock(&case["args"], &case["python"], known)
            ))),
            "{label}: observation mismatch"
        );
    } else {
        assert!(
            expectation != Dispatch::Serve && native.stdout.is_empty() && native.events.is_empty(),
            "{label}: invalid refusal"
        );
    }
    served
}

// A transfer or intake file lives under this case's random temporary
// directory. Preserve every component below that directory in the record.
pub fn portable_args(home: &Home, args: &[&str]) -> Vec<String> {
    if let ["pair", "join", key] = args {
        let marker = if key.len() == 44 {
            "<pair-key>"
        } else {
            "<invalid-key>"
        };
        return vec!["pair".into(), "join".into(), marker.into()];
    }
    // Some inputs put the path after a source name or URL.
    args.iter()
        .map(|arg| {
            common::portable((*arg).into(), &home.aliases)
                .replace(common::repo().to_str().unwrap(), "<repo>")
                .replace(home._dir.path().to_str().unwrap(), "<root>")
        })
        .collect()
}

pub fn next_case() -> String {
    let thread = std::thread::current();
    let name = thread.name().expect("named test");
    let name = name
        .strip_prefix(suite())
        .and_then(|rest| rest.strip_prefix("::"))
        .unwrap_or(name);
    let n = CALL.with(|count| count.replace(count.get() + 1));
    format!("{name}#{n}")
}

/// A planted difference uses a separate Python input as the control.
#[allow(dead_code)]
pub fn control(home: &Home, args: &[&str]) -> Observed {
    let key = next_case();
    let saved = answer(&key, start(home, args), || {
        let want = common::observe(home, args, &Side::Python);
        json!({"args":portable_args(home,args), "control":result(&want)})
    });
    assert_eq!(
        saved["args"],
        json!(portable_args(home, args)),
        "{key}: stale control"
    );
    observed(saved["control"].clone())
}

#[allow(dead_code)]
pub fn observed(mut value: Value) -> Observed {
    Observed {
        code: serde_json::from_value(value["code"].take()).unwrap(),
        stdout: serde_json::from_value(value["stdout"].take()).unwrap(),
        files: serde_json::from_value(value["files"].take()).unwrap(),
        events: serde_json::from_value(value["events"].take()).unwrap(),
    }
}

#[allow(dead_code)]
pub fn require_refusal(home: &Home, args: &[&str], label: &str) {
    if recording() {
        assert!(
            !assert_same(home, args, false, label),
            "{label}: must refuse"
        );
    } else {
        let case = replay_case(home, args, label);
        compare_dispatch(
            &case,
            &common::observe(home, args, &Side::Native),
            Dispatch::Refuse,
            label,
        );
    }
}

/// A case recorded as a refusal that native now stops with its own usage
/// error: keeps and reads Python's record, and returns the native answer.
#[allow(dead_code)]
pub fn native_stop(home: &Home, args: &[&str], label: &str) -> Observed {
    if recording() {
        let key = next_case();
        let start = start(home, args);
        let want = common::observe(home, args, &Side::Python);
        record(
            &key,
            json!({"start":start,"args": portable_args(home, args), "label": label, "served": false, "python": result(&want)}),
        );
    } else {
        replay_case(home, args, label);
    }
    common::observe(home, args, &Side::Native)
}

#[allow(dead_code)]
pub fn assert_same(home: &Home, args: &[&str], must_serve: bool, label: &str) -> bool {
    compare_live(home, args, must_serve, label).1
}

// Intentional difference (#3349). Every new answer carries a subject.
// Compare the bytes of all the old fields, including the sealed case.
#[allow(dead_code)]
pub fn compare_answer(home: &Home, args: &[&str], label: &str, title: &str) {
    if recording() {
        assert_same(home, args, true, label);
        return;
    }
    let case = replay_case(home, args, label);
    let mut got = common::observe(home, args, &Side::Native);
    if got.code == Some(0) {
        let rel = "learn/alpha/log.jsonl";
        let raw = std::fs::read(home.data.join(rel)).unwrap();
        let key = raw.starts_with(careerbrew_vault::MAGIC).then(|| {
            careerbrew_vault::synthetic::key_for_data(
                &home.data,
                std::path::Path::new(&home.key),
                false,
            )
            .unwrap()
        });
        let plain = key
            .as_ref()
            .map(|k| careerbrew_vault::open(Some(k), &raw).unwrap())
            .unwrap_or(raw);
        let rows = String::from_utf8(plain).unwrap();
        let last: serde_json::Value = serde_json::from_str(rows.lines().last().unwrap()).unwrap();
        let hash = careerbrew_learn::project::subject(&serde_json::json!({"title":title}));
        assert_eq!(last["subject"], hash);
        let added = format!(r#", "subject": "{hash}""#);
        let (before, after) = rows.rsplit_once(&added).unwrap();
        let old = format!("{before}{after}");
        let bytes = match key {
            Some(k) => careerbrew_vault::seal(&k, old.as_bytes()).unwrap(),
            None => old.into_bytes(),
        };
        *got.files
            .iter_mut()
            .find(|line| line.starts_with(rel))
            .unwrap() = common::file_line(rel, &bytes);
    }
    compare(&case, &got, true, label);
}

/// Intentional difference (#99): a wrong session id now also names the live
/// sessions of today. `live` is that list; the record lacks it.
#[allow(dead_code)]
pub fn same_naming_live(home: &Home, args: &[&str], label: &str, live: &str) {
    if recording() {
        assert_same(home, args, true, label);
        return;
    }
    let mut case = replay_case(home, args, label);
    let recorded = case["python"]["stdout"].as_str().unwrap();
    let end = "shows them) (breaks";
    assert_eq!(recorded.matches(end).count(), 1, "{label}: {recorded}");
    let named = format!("shows them); live today: {live} (breaks");
    case["python"]["stdout"] = json!(recorded.replace(end, &named));
    let native = common::observe(home, args, &Side::Native);
    compare(&case, &native, true, label);
}

/// Intentional difference (#3063): `plugin add` and `plugin refresh` now save
/// setting defaults under the settings lock, so they leave its lock file. The
/// record lacks it.
#[allow(dead_code)]
pub fn same_but_settings_lock(home: &Home, args: &[&str], label: &str) {
    if recording() {
        assert_same(home, args, true, label);
        return;
    }
    let case = replay_case(home, args, label);
    let mut native = common::observe(home, args, &Side::Native);
    native
        .files
        .retain(|file| !file.starts_with(".settings.yaml.lock "));
    compare(&case, &native, true, label);
}

/// Apply the same input and usage checks before a platform-specific comparison.
pub fn replay_case(home: &Home, args: &[&str], label: &str) -> Value {
    let key = next_case();
    let mut case = lookup(&key, &start(home, args));
    common::named_json_list(args, &mut case["python"]["stdout"]);
    // Intentional difference (#2959). Only the metric column in a plain
    // review changes. Compare all values, actions and stored files as before.
    if args.first() == Some(&"review") {
        if let Some(table) = case["python"]["stdout"].as_str() {
            let column = |line: &str| {
                let status = line.get(..9)?.trim();
                if !matches!(status, "no-data" | "KEEP" | "WATCH" | "PIVOT") {
                    return None;
                }
                let id = line.get(9..33)?.trim();
                Some(format!("{} [{id}]", careerbrew_web::label(id)))
            };
            let width = table
                .lines()
                .filter_map(column)
                .map(|s| s.len())
                .max()
                .unwrap_or(0);
            let shown: String = table
                .split_inclusive('\n')
                .map(|line| {
                    if let Some(metric) = column(line) {
                        return format!("{}{metric:<width$}{}", &line[..9], &line[33..]);
                    }
                    line.to_owned()
                })
                .collect();
            case["python"]["stdout"] = shown.into();
        }
    }
    assert_eq!(
        case["args"],
        json!(portable_args(home, args)),
        "{key}: missing or stale arguments"
    );
    assert_eq!(case["label"], label, "{key}: stale case");
    case
}

/// Intentional difference (#3182). Check the complete address, then restore
/// only Python's shorter address in memory for the recorded file comparison.
#[allow(dead_code)]
pub fn assert_whole_task_link(home: &Home, args: &[&str], link: &str, label: &str) {
    if recording() {
        assert_same(home, args, true, label);
        return;
    }
    let case = replay_case(home, args, label);
    let mut native = common::observe(home, args, &Side::Native);
    let path = "work/tasks.yaml";
    let saved = fs::read_to_string(home.data.join(path)).unwrap();
    let task = careerbrew_setup::value::yaml_read(&saved).unwrap();
    assert_eq!(task["tasks"][0]["links"][0]["url"], link);
    let end = link.char_indices().nth(300).unwrap().0;
    let earlier = saved.replacen(link, &link[..end], 1);
    let full = common::file_line(path, saved.as_bytes());
    let row = native.files.iter_mut().find(|line| **line == full).unwrap();
    *row = common::file_line(path, earlier.as_bytes());
    compare(&case, &native, true, label);
}

/// During recording, return the observation from the live comparison.
/// Replay checks and returns the native result without running Python.
pub fn compare_live(home: &Home, args: &[&str], must_serve: bool, label: &str) -> (Observed, bool) {
    if recording() {
        let key = next_case();
        let start = start(home, args);
        // These handlers require the console and binary to share a checkout
        // for local knowledge. The frozen console runs in a different tree,
        // unless the home names the built checkout (`native_checkout`).
        let shared = home
            .env
            .iter()
            .any(|(key, _)| key == "CAREERBREW_NATIVE_REPO");
        let (want, served) = if must_serve
            && !shared
            && matches!(args, ["ladder", "import", ..] | ["prep", "check", ..])
        {
            let want = common::observe(home, args, &Side::Python);
            let native = common::observe(home, args, &Side::Native);
            assert_ne!(native.code, Some(64), "{label}: native refusal");
            assert_eq!(native, want, "{label} natively");
            let mut console = common::observe(home, args, &Side::Console);
            assert!(console.events.remove(0).contains("cli.native_unsupported"));
            assert_eq!(console, want, "{label} via the frozen console");
            (want, true)
        } else {
            common::compare_live(home, args, must_serve, label)
        };
        record(
            &key,
            json!({"start":start,"args": portable_args(home, args), "label": label, "served": served, "python": result(&want)}),
        );
        return (want, served);
    }
    let case = replay_case(home, args, label);
    // Intentional difference (#3202). Replay the recorded decision after
    // the native preview. The Python answers and signed inputs stay intact.
    let direct = if let ["day", "accept-all" | "dismiss-all", _, "--yes", ..] = args {
        common::restore(home);
        let preview = common::native_command(home, &args[..3])
            .env("CAREERBREW_EVENTS", "off")
            .output()
            .unwrap();
        let code = common::review_code(&preview.stdout);
        let confirmed = [args, &["--review", code]].concat();
        common::observe_current(home, &confirmed, &Side::Native)
    } else {
        common::observe(home, args, &Side::Native)
    };
    if args.first() == Some(&"checkup") && common::repo().join("web/dist/index.html").is_file() {
        return checkup_with_a_web_build(&case, direct, label);
    }
    let served = compare(&case, &direct, must_serve, label);
    (direct, served)
}

/// `checkup` has a row for the web build of this checkout. The answers were
/// recorded without a build, and the job `native-cli-replay` has none,
/// so it compares every byte. A nextest run has a build,
/// which changes that row, the counts and the page. Compare the rest there.
fn checkup_with_a_web_build(case: &Value, native: Observed, label: &str) -> (Observed, bool) {
    let served = native.code != Some(64);
    let was_served = case["served"].as_bool().expect("recorded dispatch");
    assert!(!was_served || served, "{label}: native coverage regressed");
    if !served {
        return (native, false);
    }
    checkup_report(&case["python"], &native, label);
    (native, true)
}

pub fn checkup_report(expected: &Value, native: &Observed, label: &str) {
    let names = |files: &[String]| -> Vec<String> {
        let name = |line: &String| line.split(' ').next().unwrap().to_owned();
        files.iter().map(name).collect()
    };
    let want = observed(expected.clone());
    assert_eq!(names(&native.files), names(&want.files), "{label}: files");
    assert_eq!(native.events.len(), want.events.len(), "{label}: events");
    let rows = |text: &str| -> Vec<String> {
        let row = |line: &&str| line.starts_with("pass  ") || line.starts_with("FAIL  ");
        let web = |line: &str| line.contains("web app built (web/dist)");
        let shown = |line: &str| (if web(line) { "web build" } else { line }).to_owned();
        text.lines().filter(row).map(shown).collect()
    };
    let recorded = rows(&want.stdout);
    assert_eq!(rows(&native.stdout), recorded, "{label}: rows");
    // The web build row alone can turn exit 1 into exit 0.
    if recorded.iter().any(|row| row.starts_with("FAIL  ")) {
        assert_eq!(native.code, want.code, "{label}: exit");
    }
}

#[test]
#[should_panic(expected = "observation mismatch")]
fn rejects_wrong_record() {
    let native = Observed {
        code: Some(0),
        stdout: "actual".into(),
        files: vec![],
        events: vec![],
    };
    let wrong =
        json!({"served":false, "python":{"code":0, "stdout":"wrong", "files":[], "events":[]}});
    compare(&wrong, &native, false, "planted error");
}

#[test]
#[should_panic(expected = "must refuse")]
fn a_required_refusal_cannot_be_served() {
    let native = Observed {
        code: Some(0),
        stdout: "same".into(),
        files: vec![],
        events: vec![],
    };
    let case = json!({"served":false,"python":result(&native)});
    compare_dispatch(
        &case,
        &native,
        Dispatch::Refuse,
        "planted successful response",
    );
}

#[test]
fn recorded_refusal_can_be_served() {
    let native = Observed {
        code: Some(0),
        stdout: "ready".into(),
        files: vec![],
        events: vec![],
    };
    let case = json!({"served":false,"python":{"code":0,"stdout":"ready","files":[],"events":[]}});
    assert!(compare(&case, &native, false, "new native answer"));
}

#[test]
#[should_panic(expected = "native coverage regressed")]
fn recorded_service_cannot_be_refused() {
    let refusal = Observed {
        code: Some(64),
        stdout: String::new(),
        files: vec![],
        events: vec![],
    };
    let case = json!({"served":true,"python":{"code":0,"stdout":"ready","files":[],"events":[]}});
    compare(&case, &refusal, false, "lost native answer");
}

/// Job cases can print identifying labels or raw compensation figures.
/// Compare exact output bytes by digest. Never save those literals in JSON.
#[allow(dead_code)]
pub fn job_output(mut output: Observed) -> Observed {
    if !output.stdout.is_empty() {
        output.stdout = format!("sha256:{}", careerbrew_day::sha256_hex(&output.stdout));
    }
    output
}

#[allow(dead_code)]
pub fn job_case(home: &Home, args: &[&str], must_serve: bool, label: &str) {
    job_case_renamed(home, args, must_serve, label, &[]);
}

/// [`job_case`] for output that names a command renamed after its record was
/// made. Native output that already equals the record stays; otherwise each
/// (new, recorded) pair is put back before the comparison.
#[allow(dead_code)]
pub fn job_case_renamed(
    home: &Home,
    args: &[&str],
    must_serve: bool,
    label: &str,
    renamed: &[(&str, &str)],
) {
    job_case_undone(home, args, must_serve, label, renamed, &|_| {});
}

/// [`job_case_renamed`] with an intended difference that `undo` takes out of
/// the native answer before the comparison.
#[allow(dead_code)]
pub fn job_case_undone(
    home: &Home,
    args: &[&str],
    must_serve: bool,
    label: &str,
    renamed: &[(&str, &str)],
    undo: &dyn Fn(&mut Observed),
) {
    let key = next_case();
    let inputs = careerbrew_day::sha256_hex(&json!(portable_args(home, args)).to_string());
    let case = answer(&key, json!([start(home, args), label]), || {
        let (want, served) = common::compare_live(home, args, must_serve, label);
        assert!(must_serve || !served, "{label}: must refuse");
        json!({"inputs":inputs,"served":served,"python":result(&job_output(want))})
    });
    assert_eq!(case["inputs"], inputs, "{key}: stale job arguments");
    if !recording() {
        let mut raw = common::observe(home, args, &Side::Native);
        undo(&mut raw);
        let mut native = job_output(raw.clone());
        if case["python"] != result(&native) {
            let mut before = raw;
            for (new, recorded) in renamed {
                before.stdout = before.stdout.replace(new, recorded);
            }
            native = job_output(before);
        }
        compare_dispatch(
            &case,
            &native,
            if must_serve {
                Dispatch::Serve
            } else {
                Dispatch::Refuse
            },
            label,
        );
    }
}

#[test]
fn replay_signs_files_arguments_and_environment() {
    // Other tests of this binary set the shared clock while this one runs.
    let scenario = |files| {
        let mut home = isolated_setup(&Setup {
            id: "signature",
            cli: &[],
            files,
        });
        common::with_env(&mut home, "CAREERBREW_NOW", "2026-11-20T10:00:00+00:00");
        common::with_env(&mut home, "TZ", ZONE);
        home
    };
    let mut home = scenario(&[("fixture.txt", "a")]);
    let args = &["checkup"];
    let expected = start(&home, args);
    assert_eq!(expected, start(&home, args));
    assert_ne!(expected, start(&scenario(&[("fixture.txt", "b")]), args));
    assert_ne!(expected, start(&home, &["checkup", "--offline"]));
    let mode = home._dir.path().join("snap/data/.encryption.lock");
    fs::write(&mode, "").unwrap();
    assert_eq!(expected, start(&home, args));
    fs::write(&mode, "unexpected").unwrap();
    assert_ne!(expected, start(&home, args));
    fs::remove_file(mode).unwrap();
    let planted = home._dir.path().join("snap/data/fixture.txt");
    fs::write(&planted, "b").unwrap();
    assert_ne!(expected, start(&home, args));
    fs::write(planted, "a").unwrap();
    common::with_env(&mut home, "CAREERBREW_NOW", "2026-11-20T10:01:00+00:00");
    assert_ne!(expected, start(&home, args));
    common::with_env(&mut home, "CAREERBREW_NOW", "2026-11-20T10:00:00+00:00");
    assert_eq!(expected, start(&home, args));
    common::with_env(&mut home, "SYNTHETIC_FLAG", "1");
    assert_ne!(expected, start(&home, args));
    common::fake_tools(&mut home, &[("tool", "exit 0")]);
    let signed = start(&home, args);
    fs::write(
        home._dir.path().join("fake-bin/tool"),
        "#!/bin/sh\nexit 1\n",
    )
    .unwrap();
    assert_ne!(signed, start(&home, args));
    use std::os::unix::fs::PermissionsExt;
    let edited = start(&home, args);
    fs::set_permissions(
        home._dir.path().join("fake-bin/tool"),
        fs::Permissions::from_mode(0o644),
    )
    .unwrap();
    assert_ne!(edited, start(&home, args));
    let external = home._dir.path().join("external");
    let response = external.join("response.json");
    home.oracle_inputs.push(external.clone());
    let missing = start(&home, args);
    fs::create_dir(&external).unwrap();
    fs::write(&response, "{\"items\":[]}").unwrap();
    let planted = start(&home, args);
    assert_ne!(missing, planted);
    fs::write(&response, "{\"items\":[1]}").unwrap();
    assert_ne!(planted, start(&home, args));
}

#[test]
#[should_panic(expected = "record again")]
fn stale_probe_is_rejected() {
    check_start(
        &json!({"start":digest(&json!(["a"]))}),
        &digest(&json!(["b"])),
        "probe",
    );
}
