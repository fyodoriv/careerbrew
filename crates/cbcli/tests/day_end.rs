//! A first `day end` without Python against what the pinned Python prints,
//! writes and logs for the same synthetic home (#1401). Record
//! `fixtures/day_end.json` again with the hosted `oracle-drivers` recording.
//! The other Python answers are in `common/oracle/day_end.json`.
mod common;
#[path = "common/oracle.rs"]
mod oracle;

use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};
use std::process::Command;

const EVENTS: &[&str] = &[
    "day.log",
    "calendar.error",
    "work.ladder_grade",
    "workday.loop",
    "report.write",
    "workday.end",
];
const FIELDS: &[&str] = &[
    "event",
    "status",
    "action",
    "items",
    "command",
    "done",
    "blockers",
    "next",
    "lines",
    "none",
    "strong",
    "stopped",
    "left",
    "by_clock",
    "prs",
    "questions",
    "loops_left",
    "pm_edited",
    "steps_waiting",
    "steps_running",
    "steps_done",
    "steps_blocked",
    "steps_failed",
    "needs_you",
];

fn str_of(value: &Value) -> &str {
    value.as_str().unwrap()
}

fn home_of(case: &Value, base: &Path) -> PathBuf {
    let root = base.join("data");
    for (name, body) in case["files"].as_object().unwrap() {
        let path = root.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, str_of(body)).unwrap();
    }
    root
}

fn native(root: &Path, base: &Path, case: &Value) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_careerbrew-native"));
    command
        .args(["day", "end"])
        .args(case["args"].as_array().unwrap().iter().map(str_of))
        .current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."))
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", base)
        .env("CAREERBREW_HOME", careerbrew_vault::test_home::marked(root))
        .env("CAREERBREW_KEY_FILE", base.join("backup.key"))
        .env("CAREERBREW_NOW", str_of(&case["now"]))
        .env("CAREERBREW_ENCRYPT", "off")
        .env("CAREERBREW_EVENTS", "on")
        .env("DO_NOT_TRACK", "1");
    command
}

/// The exit code and the text with all three streams on a pseudo-terminal.
fn on_terminal(mut command: Command) -> (Option<i32>, String) {
    use std::{fs::File, io::Read, os::fd::FromRawFd, ptr};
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
    let (mut reader, terminal) = unsafe { (File::from_raw_fd(master), File::from_raw_fd(slave)) };
    let mut child = command
        .stdin(terminal.try_clone().unwrap())
        .stdout(terminal.try_clone().unwrap())
        .stderr(terminal)
        .spawn()
        .unwrap();
    drop(command);
    let mut out = Vec::new();
    let mut part = [0; 4096];
    // The read ends with an error on Linux once the child closes the terminal.
    while let Ok(count) = reader.read(&mut part) {
        if count == 0 {
            break;
        }
        out.extend_from_slice(&part[..count]);
    }
    let code = child.wait().unwrap().code();
    (code, String::from_utf8_lossy(&out).replace("\r\n", "\n"))
}

/// The base folder and the real clock of the PM draft, masked on both sides.
fn masked(text: &str, base: &Path) -> String {
    let mut text = text.replace(base.to_str().unwrap(), "<base>");
    // `--json` prints a space after the colon; a stored file does too.
    let mark = "\"updated_at\": \"";
    let mut from = 0;
    while let Some(at) = text[from..].find(mark).map(|i| from + i + mark.len()) {
        let end = text[at..].find('"').map_or(at, |i| at + i);
        text.replace_range(at..end, "");
        from = at;
    }
    text
}

fn events(root: &Path) -> Vec<Value> {
    let text = std::fs::read_to_string(root.join("logs/events.jsonl")).unwrap_or_default();
    text.lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .filter(|row| EVENTS.contains(&str_of(&row["event"])))
        .map(|row| {
            let kept = FIELDS
                .iter()
                .filter_map(|key| Some(((*key).to_owned(), row.get(*key)?.clone())))
                .collect::<Map<_, _>>();
            Value::Object(kept)
        })
        .collect()
}

fn written(root: &Path, base: &Path, day: &str) -> Value {
    let mut out = Map::new();
    for name in [
        format!("day/work-{day}.json"),
        format!("day/handoff-{day}.json"),
    ] {
        let value = std::fs::read_to_string(root.join(&name))
            .ok()
            .map(|text| serde_json::from_str::<Value>(&masked(&text, base)).unwrap());
        let mut value = value.unwrap_or(Value::Null);
        // #1: Python files have no schema stamp.
        if name.starts_with("day/work-") {
            if let Some(map) = value.as_object_mut() {
                map.remove("version");
                map.remove("updated_at");
            }
        }
        out.insert(name, value);
    }
    let log = format!("day/log-{day}.md");
    let text = std::fs::read_to_string(root.join(&log)).ok();
    out.insert(log, json!(text));
    let mut names = vec![
        format!("day/pm-shown-{day}.json"),
        "day/loops.json".to_owned(),
    ];
    if let Ok(pages) = std::fs::read_dir(root.join("out/reports")) {
        for page in pages {
            let name = page.unwrap().file_name().into_string().unwrap();
            names.push(format!("out/reports/{name}"));
        }
    }
    for name in names {
        let text = std::fs::read_to_string(root.join(&name)).ok();
        out.insert(name, json!(text.map(|text| masked(&text, base))));
    }
    Value::Object(out)
}

#[test]
fn a_first_day_end_is_native_and_matches_python() {
    let record: Value = serde_json::from_str(include_str!("fixtures/day_end.json")).unwrap();
    let cases = record["cases"].as_array().unwrap();
    assert!(!cases.is_empty());
    let mut failed = Vec::new();
    for case in cases {
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path().canonicalize().unwrap();
        let root = home_of(case, &base);
        let mut command = native(&root, &base, case);
        let (code, stdout, stderr) = if case["terminal"] == json!(true) {
            let (code, text) = on_terminal(command);
            (code, text, String::new())
        } else {
            let out = command.output().unwrap();
            (
                out.status.code(),
                String::from_utf8_lossy(&out.stdout).into_owned(),
                String::from_utf8_lossy(&out.stderr).into_owned(),
            )
        };
        let day = &str_of(&case["now"])[..10];
        let got = json!({
            "code": code,
            "stdout": masked(&stdout, &base),
            "written": written(&root, &base, day),
            "events": events(&root),
        });
        let want = json!({
            "code": 0,
            "stdout": case["stdout"],
            "written": case["written"],
            "events": case["events"],
        });
        if got != want {
            failed.push(format!(
                "{}\n got: {got}\nwant: {want}\nerr: {stderr}",
                str_of(&case["name"])
            ));
        }
    }
    assert!(failed.is_empty(), "{}", failed.join("\n\n"));
}

/// `python -m careerbrew` with `args`, in the native command's home and clock.
fn in_python<'a>(native: &Command, args: impl IntoIterator<Item = &'a std::ffi::OsStr>) -> Command {
    let mut command = Command::new(common::repo().join(".venv/bin/python"));
    command
        .env_clear()
        .envs(
            native
                .get_envs()
                .filter_map(|(key, value)| Some((key, value?))),
        )
        .current_dir(native.get_current_dir().unwrap())
        .env("CAREERBREW_NATIVE", "off")
        .env("PYTHONPATH", common::model_guard())
        .args(["-m", "careerbrew"])
        .args(args);
    command
}

#[test]
fn a_first_day_end_handles_an_empty_loop_store() {
    let record: Value = serde_json::from_str(include_str!("fixtures/day_end.json")).unwrap();
    let case = record["cases"]
        .as_array()
        .unwrap()
        .iter()
        .find(|case| case["name"] == "busy-json")
        .unwrap();
    let day = &str_of(&case["now"])[..10];
    let observe = |python| {
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path().canonicalize().unwrap();
        let root = home_of(case, &base);
        std::fs::write(root.join("day/loops.json"), "{}\n").unwrap();
        let native = native(&root, &base, case);
        let mut command = if python {
            in_python(&native, native.get_args())
        } else {
            native
        };
        let output = command.output().unwrap();
        json!({
            "code": output.status.code(),
            "stdout": masked(&String::from_utf8(output.stdout).unwrap(), &base),
            "written": written(&root, &base, day),
            "events": events(&root),
        })
    };
    let inputs = json!([case["files"], case["args"], case["now"]]);
    let python = oracle::answer("empty-loop-store", inputs, || observe(true));
    assert_eq!(python["code"], 0);
    assert_eq!(observe(false), python);
}

/// Python stamps an event with the real clock, never with the pinned day.
const ANY_TIME: &str = "2000-01-01T00:00:00Z";

/// The data folder as text that does not depend on the machine or the run.
/// The event log keeps the fields this suite compares, at one fixed time.
/// Native then starts from these cut files, not from Python's as written:
/// `updated_at` is empty and event rows hold only the compared fields.
fn saved(root: &Path, base: &Path) -> Value {
    let mut out = Map::new();
    for (path, bytes) in folder(root) {
        let name = path.strip_prefix(root).unwrap().to_str().unwrap();
        let mut text = masked(&String::from_utf8(bytes).unwrap(), base)
            .replace(common::repo().to_str().unwrap(), "<repo>");
        if name == "logs/events.jsonl" {
            text = text
                .lines()
                .map(|line| {
                    let mut row: Map<String, Value> = serde_json::from_str(line).unwrap();
                    row.retain(|key, _| FIELDS.contains(&key.as_str()));
                    row.insert("ts".to_owned(), json!(ANY_TIME));
                    format!("{}\n", Value::Object(row))
                })
                .collect();
        }
        out.insert(name.to_owned(), json!(text));
    }
    Value::Object(out)
}

fn restored(files: &Value, root: &Path, base: &Path) {
    for (name, text) in files.as_object().unwrap() {
        let path = root.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let text = str_of(text)
            .replace("<base>", base.to_str().unwrap())
            .replace("<repo>", common::repo().to_str().unwrap());
        std::fs::write(path, text).unwrap();
    }
}

/// The owner's edited PM draft is the end's output, and the end stays native
/// (#265).
#[test]
fn a_first_day_end_shows_the_edited_draft_as_python_does() {
    let record: Value = serde_json::from_str(include_str!("fixtures/day_end.json")).unwrap();
    let draft = "Daily update: zq-synthetic-canary shipped.\nA second line the owner typed.\n";
    // Only a terminal is shown the draft, so `terminal` proves which text it is.
    for name in ["new", "busy", "terminal"] {
        let case = record["cases"]
            .as_array()
            .unwrap()
            .iter()
            .find(|case| case["name"] == name)
            .unwrap();
        let day = &str_of(&case["now"])[..10];
        let observe = |python| {
            let temp = tempfile::tempdir().unwrap();
            let base = temp.path().canonicalize().unwrap();
            let root = home_of(case, &base);
            std::fs::create_dir_all(root.join("day")).unwrap();
            std::fs::write(root.join(format!("day/pm-{day}.md")), draft).unwrap();
            let native = native(&root, &base, case);
            let mut command = if python {
                in_python(&native, native.get_args())
            } else {
                native
            };
            let (code, stdout) = if case["terminal"] == json!(true) {
                let (code, text) = on_terminal(command);
                for line in draft.lines() {
                    assert!(text.contains(line), "{line}: {text}");
                }
                (code, text)
            } else {
                let output = command.output().unwrap();
                let stdout = String::from_utf8(output.stdout).unwrap();
                assert!(!stdout.contains("zq-synthetic-canary"), "{stdout}");
                (output.status.code(), stdout)
            };
            json!({
                "code": code,
                "stdout": masked(&stdout, &base),
                "written": written(&root, &base, day),
                "events": events(&root),
            })
        };
        let inputs = json!([case["files"], case["args"], case["now"], draft]);
        let python = oracle::answer(&format!("edited-draft-{name}"), inputs, || observe(true));
        assert_eq!(python["code"], 0, "{python}");
        let work = &python["written"][format!("day/work-{day}.json")];
        assert_eq!(work["end"]["pm"]["edited"], true, "{python}");
        assert_eq!(observe(false), python);
    }
}

/// `day plan` saves `day/plan-<date>.json`; the day's first end stays native.
#[test]
fn a_first_day_end_after_day_plan_matches_python() {
    let record: Value = serde_json::from_str(include_str!("fixtures/day_end.json")).unwrap();
    let task = "tasks:\n  - {id: T1, title: Write the synthetic note, estimate_hours: 1}\n";
    for (name, tasks) in [("new", None), ("busy", None), ("busy", Some(task))] {
        let case = record["cases"]
            .as_array()
            .unwrap()
            .iter()
            .find(|case| case["name"] == name)
            .unwrap();
        let day = &str_of(&case["now"])[..10];
        let start = || {
            let temp = tempfile::tempdir().unwrap();
            let base = temp.path().canonicalize().unwrap();
            let root = home_of(case, &base);
            if let Some(tasks) = tasks {
                std::fs::create_dir_all(root.join("work")).unwrap();
                std::fs::write(root.join("work/tasks.yaml"), tasks).unwrap();
            }
            (temp, base, root)
        };
        let inputs = json!([case["files"], case["args"], case["now"], tasks]);
        let key = format!("after-plan-{name}-{}", tasks.is_some());
        // Native `day plan` refuses this home, so replay starts from the files
        // that Python's `day plan` left.
        let planned = oracle::answer(&format!("{key}-files"), inputs.clone(), || {
            let (_temp, base, root) = start();
            let native = native(&root, &base, case);
            let out = in_python(&native, ["day".as_ref(), "plan".as_ref()])
                .output()
                .unwrap();
            assert!(out.status.success(), "{out:?}");
            assert!(root.join(format!("day/plan-{day}.json")).is_file());
            saved(&root, &base)
        });
        let observe = |python| {
            let (_temp, base, root) = start();
            let native = native(&root, &base, case);
            let mut command = if python {
                let out = in_python(&native, ["day".as_ref(), "plan".as_ref()])
                    .output()
                    .unwrap();
                assert!(out.status.success(), "{out:?}");
                in_python(&native, native.get_args())
            } else {
                restored(&planned, &root, &base);
                native
            };
            let output = command.output().unwrap();
            json!({
                "code": output.status.code(),
                "stdout": masked(&String::from_utf8(output.stdout).unwrap(), &base),
                "written": written(&root, &base, day),
                "events": events(&root),
            })
        };
        let python = oracle::answer(&key, inputs, || observe(true));
        assert_eq!(python["code"], 0, "{name}");
        assert_eq!(observe(false), python, "{name}");
    }
}

/// Every file under `root` with data: no folder and no empty lock file.
fn folder(root: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut out = Vec::new();
    let mut dirs = vec![root.to_path_buf()];
    while let Some(dir) = dirs.pop() {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                dirs.push(path);
            } else {
                let bytes = std::fs::read(&path).unwrap();
                if !(bytes.is_empty() && path.to_string_lossy().ends_with(".lock")) {
                    out.push((path, bytes));
                }
            }
        }
    }
    out.sort();
    out
}

/// A refused first end stops before the day is claimed, and Python runs the
/// whole command when it hands over. Reading may leave empty lock files, which hold no data.
#[test]
fn a_refused_day_end_writes_no_data() {
    let record: Value = serde_json::from_str(include_str!("fixtures/day_end.json")).unwrap();
    let cases = record["cases"].as_array().unwrap();
    let busy = cases.iter().find(|case| case["name"] == "busy").unwrap();
    let draft = "day/pm-2026-11-05.md";
    let cases: [(&str, &str, &[u8]); 5] = [
        ("a damaged loop store", "day/loops.json", b"{"),
        (
            "an edit history that is a folder",
            "day/pm-edits.jsonl/x",
            b"",
        ),
        ("a draft with CRLF line ends", draft, b"one\r\ntwo\r\n"),
        ("a draft that is not UTF-8", draft, b"\xff\xfe synthetic\n"),
        ("a draft that is a folder", "day/pm-2026-11-05.md/x", b""),
    ];
    for (name, file, contents) in cases {
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path().canonicalize().unwrap();
        let root = home_of(busy, &base);
        if let Some(history) = file.strip_suffix("/x") {
            std::fs::create_dir_all(root.join(history)).unwrap();
        } else {
            std::fs::write(root.join(file), contents).unwrap();
        }
        let before = folder(&root);
        let out = native(&root, &base, busy).output().unwrap();
        // Python stops on a damaged loop store, so native refuses it by name.
        let refused = file == "day/loops.json";
        // An unreadable edit history stops with a message before any write.
        let damaged = file.starts_with("day/pm-edits.jsonl");
        let code = match (refused, damaged) {
            (true, _) => 2,
            (_, true) => 1,
            _ => 64,
        };
        assert_eq!(out.status.code(), Some(code), "{name}");
        if damaged {
            let error = String::from_utf8_lossy(&out.stderr);
            assert!(
                error.starts_with("error: day/pm-edits.jsonl, line 1: ")
                    && error.trim_end().ends_with("Nothing was changed."),
                "{name}: {error}"
            );
        }
        assert_eq!(out.stdout.is_empty(), !refused, "{name}");
        let mut after = folder(&root);
        // A refusal writes its `cli.run` row, and no user data.
        if refused {
            after.retain(|(path, _)| !path.starts_with(root.join("logs")));
        }
        assert_eq!(after, before, "{name}");
    }
}

/// Both runs look before either claims the end, so one loses the claim.
#[test]
fn a_second_day_end_at_the_same_time_says_already_ended() {
    let record: Value = serde_json::from_str(include_str!("fixtures/day_end.json")).unwrap();
    let cases = record["cases"].as_array().unwrap();
    let case = cases.iter().find(|case| case["name"] == "new").unwrap();
    let temp = tempfile::tempdir().unwrap();
    let base = temp.path().canonicalize().unwrap();
    let root = home_of(case, &base);
    let day = &str_of(&case["now"])[..10];
    std::fs::create_dir_all(root.join("day")).unwrap();
    let held = std::fs::File::create(root.join(format!("day/.work-{day}.json.lock"))).unwrap();
    held.lock().unwrap();
    let mut runs: Vec<_> = (0..2)
        .map(|_| {
            native(&root, &base, case)
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::piped())
                .spawn()
                .unwrap()
        })
        .collect();
    std::thread::sleep(std::time::Duration::from_secs(3));
    for run in &mut runs {
        assert!(
            run.try_wait().unwrap().is_none(),
            "no run waits for the day"
        );
    }
    held.unlock().unwrap();
    let said: Vec<String> = runs
        .into_iter()
        .map(|run| {
            let out = run.wait_with_output().unwrap();
            let text = String::from_utf8(out.stdout).unwrap();
            assert_eq!(out.status.code(), Some(0), "{text}");
            text
        })
        .collect();
    let count = |want: &str| said.iter().filter(|text| text.contains(want)).count();
    assert_eq!(count("end of day: already ended at"), 1, "{said:?}");
    assert_eq!(count("end of day: PM draft ready"), 1, "{said:?}");
    let ends = events(&root);
    let ends = ends.iter().filter(|row| row["event"] == "workday.end");
    assert_eq!(ends.count(), 1);
}

fn until<T>(what: &str, mut ready: impl FnMut() -> Option<T>) -> T {
    let started = std::time::Instant::now();
    loop {
        if let Some(value) = ready() {
            return value;
        }
        assert!(started.elapsed().as_secs() < 60, "{what}");
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

const SIGN_IN: &str = r#"{"access_token":"synthetic-access","expires_in":3600}"#;

/// The "new" case with a device sign-in for its calendar: the home, the
/// recorded answers and the path of the sign-in answer.
fn signed_in_home(base: &Path) -> (Value, PathBuf, PathBuf, PathBuf) {
    let record: Value = serde_json::from_str(include_str!("fixtures/day_end.json")).unwrap();
    let cases = record["cases"].as_array().unwrap();
    let case = cases.iter().find(|case| case["name"] == "new").unwrap();
    let root = home_of(case, base);
    std::fs::create_dir_all(root.join("work")).unwrap();
    std::fs::write(root.join(".plaintext"), "").unwrap();
    std::fs::write(
        root.join("work/connectors.yaml"),
        "connectors:\n- {kind: outlook, auth: device, client_id: synthetic, token: 'env:SYNTHETIC_OUTLOOK'}\n",
    )
    .unwrap();
    let http = base.join("http");
    let graph = http.join("graph.microsoft.com");
    std::fs::create_dir_all(&graph).unwrap();
    std::fs::write(graph.join("v1.0_me_calendarView.json"), r#"{"value":[]}"#).unwrap();
    let login = http.join("login.microsoftonline.com");
    std::fs::create_dir_all(&login).unwrap();
    let sign_in = login.join("organizations_oauth2_v2.0_token.json");
    (case.clone(), root, http, sign_in)
}

fn signed_in(root: &Path, base: &Path, case: &Value, http: &Path) -> Command {
    let mut command = native(root, base, case);
    command
        .env("CAREERBREW_HTTP_FIXTURES", http)
        .env("SYNTHETIC_OUTLOOK", "synthetic");
    command
}

/// The sign-in answer is a pipe, so the run that holds the day stays inside its
/// first calendar request. The other run waits for that run's lock (#3138): it
/// is not in a request, and it answers only when the day has really ended.
#[test]
fn the_run_that_loses_the_claim_asks_no_calendar() {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    use std::process::Stdio;

    let temp = tempfile::tempdir().unwrap();
    let base = temp.path().canonicalize().unwrap();
    let (case, root, http, pipe) = signed_in_home(&base);
    let name = std::ffi::CString::new(pipe.to_str().unwrap()).unwrap();
    // SAFETY: `name` is a path that ends in NUL and lives through the call.
    assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
    let start = || {
        signed_in(&root, &base, &case, &http)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap()
    };
    // Opening the pipe to write works only while a run reads it.
    let asked = || {
        std::fs::OpenOptions::new()
            .write(true)
            .custom_flags(libc::O_NONBLOCK)
            .open(&pipe)
            .ok()
    };

    let mut first = start();
    let mut held = until("the first run asks no calendar", &asked);
    let mut second = start();
    #[cfg(target_os = "linux")]
    assert!(common::waiting_on_lock(
        &second,
        &root.join("logs/.day-end.lock")
    ));
    assert!(
        second.try_wait().unwrap().is_none(),
        "the day has not ended"
    );

    // Later requests of the first run read a file, not the pipe.
    let next = base.join("sign-in.json");
    std::fs::write(&next, SIGN_IN).unwrap();
    std::fs::rename(&next, &pipe).unwrap();
    held.write_all(SIGN_IN.as_bytes()).unwrap();
    drop(held);
    until("the first run does not end", || first.try_wait().unwrap());
    let first = first.wait_with_output().unwrap();
    let said = String::from_utf8(first.stdout).unwrap();
    assert_eq!(first.status.code(), Some(0), "{said}");
    assert!(said.contains("end of day: PM draft ready"), "{said}");
    let second = second.wait_with_output().unwrap();
    let said = String::from_utf8(second.stdout).unwrap();
    assert_eq!(second.status.code(), Some(0), "{said}");
    assert!(said.contains("end of day: already ended at"), "{said}");
    let ends = events(&root);
    let ends = ends.iter().filter(|row| row["event"] == "workday.end");
    assert_eq!(ends.count(), 1);
}

/// The day file's `end`, or null when the day is not claimed.
fn claimed_end(root: &Path, day: &str) -> Value {
    let work = std::fs::read(root.join(format!("day/work-{day}.json")));
    work.map_or(Value::Null, |bytes| {
        serde_json::from_slice::<Value>(&bytes).unwrap()["end"].clone()
    })
}

fn said(out: &std::process::Output) -> String {
    String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr)
}

/// A closed promise with a source that is not an object stops the PM draft.
/// It is found before the claim and before any request.
#[test]
fn a_draft_that_only_python_reads_hands_over_before_the_claim() {
    const PROJECTS: &str = "projects:\n  p: {title: P, kind: promise, state: archived, \
        archived_at: '2026-01-01', promise: {closed: done}, sources: [3]}\n";
    for fresh in [false, true] {
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path().canonicalize().unwrap();
        let (case, root, http, sign_in) = signed_in_home(&base);
        std::fs::write(sign_in, SIGN_IN).unwrap();
        std::fs::write(root.join("work/projects.yaml"), PROJECTS).unwrap();
        let mut command = signed_in(&root, &base, &case, &http);
        if fresh {
            std::fs::remove_file(root.join(".plaintext")).unwrap();
            std::fs::remove_file(root.join("work/connectors.yaml")).unwrap();
            command.env_remove("CAREERBREW_ENCRYPT");
        }
        let out = command.output().unwrap();
        assert_eq!(out.status.code(), Some(64), "{fresh}: {}", said(&out));
        let day = &str_of(&case["now"])[..10];
        assert_eq!(claimed_end(&root, day), Value::Null, "{fresh}");
        assert!(!base.join("backup.key").exists(), "{fresh}");
    }
}

/// Python reads a calendar inside a calendar, so it does not stop the end. The
/// step suite `step_calendar_notes` compares the answer with Python's.
#[test]
fn a_calendar_inside_a_calendar_does_not_stop_the_end() {
    let temp = tempfile::tempdir().unwrap();
    let base = temp.path().canonicalize().unwrap();
    let (case, root, http, _) = signed_in_home(&base);
    std::fs::remove_file(root.join("work/connectors.yaml")).unwrap();
    std::fs::create_dir_all(root.join("day")).unwrap();
    std::fs::write(
        root.join("day/calendars.yaml"),
        "calendars:\n- {kind: ics, url: 'env:SYNTHETIC_FEED'}\n",
    )
    .unwrap();
    let feed = http.join("calendar.example.com");
    std::fs::create_dir_all(&feed).unwrap();
    std::fs::write(
        feed.join("feed.ics.xml"),
        "BEGIN:VCALENDAR\r\nBEGIN:VCALENDAR\r\nEND:VCALENDAR\r\nEND:VCALENDAR\r\n",
    )
    .unwrap();
    let out = signed_in(&root, &base, &case, &http)
        .env("SYNTHETIC_FEED", "https://calendar.example.com/feed.ics")
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", said(&out));
    let day = &str_of(&case["now"])[..10];
    let end = claimed_end(&root, day);
    assert_eq!(end["by"], "owner");
    assert_eq!(end["at"], format!("{day}T17:40-05:00"), "{end}");
}

/// The proxy route of every subscription is checked before the claim and
/// before the first request.
#[test]
fn a_subscription_behind_a_proxy_hands_over_before_any_write_or_request() {
    for direct in [false, true] {
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path().canonicalize().unwrap();
        let (case, root, _, _) = signed_in_home(&base);
        std::fs::remove_file(root.join("work/connectors.yaml")).unwrap();
        // A request for the direct feed would reach this listener.
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        server.set_nonblocking(true).unwrap();
        let port = server.local_addr().unwrap().port();
        let first = if direct {
            "- {kind: ics, url: 'env:SYNTHETIC_DIRECT'}\n"
        } else {
            // A fresh encrypted home: no plain mark and no key yet.
            std::fs::remove_file(root.join(".plaintext")).unwrap();
            ""
        };
        std::fs::create_dir_all(root.join("day")).unwrap();
        std::fs::write(
            root.join("day/calendars.yaml"),
            format!("calendars:\n{first}- {{kind: ics, url: 'env:SYNTHETIC_FEED'}}\n"),
        )
        .unwrap();
        let mut command = native(&root, &base, &case);
        command
            .env(
                "SYNTHETIC_DIRECT",
                format!("https://127.0.0.1:{port}/a.ics"),
            )
            .env("SYNTHETIC_FEED", "https://calendar.example.com/b.ics")
            .env("HTTPS_PROXY", "http://127.0.0.1:9")
            .env("NO_PROXY", "127.0.0.1");
        if !direct {
            command.env_remove("CAREERBREW_ENCRYPT");
        }
        let out = command.output().unwrap();
        assert_eq!(out.status.code(), Some(64), "{direct}: {}", said(&out));
        let day = &str_of(&case["now"])[..10];
        assert_eq!(claimed_end(&root, day), Value::Null, "{direct}");
        assert!(!base.join("backup.key").exists(), "{direct}");
        assert!(server.accept().is_err(), "{direct}: a feed was asked");
    }
}

/// The "new" case with one `op://` calendar link. The stand-in `op` logs each
/// start and answers with a local calendar file.
fn op_calendar_home(base: &Path) -> (Value, PathBuf) {
    use std::os::unix::fs::PermissionsExt;
    let (case, root, _, _) = signed_in_home(base);
    std::fs::remove_file(root.join("work/connectors.yaml")).unwrap();
    std::fs::create_dir_all(root.join("day")).unwrap();
    std::fs::write(
        root.join("day/calendars.yaml"),
        "calendars:\n- {kind: ics, url: 'op://synthetic/calendar/url'}\n",
    )
    .unwrap();
    let feed = base.join("feed.ics");
    std::fs::write(&feed, "BEGIN:VCALENDAR\r\nEND:VCALENDAR\r\n").unwrap();
    std::fs::create_dir_all(base.join("bin")).unwrap();
    let op = base.join("bin/op");
    std::fs::write(
        &op,
        format!(
            "#!/bin/sh\necho \"$2\" >> '{}'\necho 'file://{}'\n",
            base.join("op.log").display(),
            feed.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(op, std::fs::Permissions::from_mode(0o700)).unwrap();
    (case, root)
}

fn op_starts(base: &Path) -> usize {
    std::fs::read_to_string(base.join("op.log")).map_or(0, |log| log.lines().count())
}

fn with_op(mut command: Command, base: &Path) -> Command {
    command.env(
        "PATH",
        format!("{}:/usr/bin:/bin", base.join("bin").display()),
    );
    command
}

/// A proxy can decline a link's host, so the command hands over before the
/// secret tool starts. Without one, the link is looked up once.
#[test]
fn a_secret_tool_link_is_looked_up_once_and_never_before_a_proxy_hand_over() {
    let temp = tempfile::tempdir().unwrap();
    let base = temp.path().canonicalize().unwrap();
    let (case, root) = op_calendar_home(&base);
    let out = with_op(native(&root, &base, &case), &base)
        .env("HTTPS_PROXY", "http://127.0.0.1:9")
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(64), "{}", said(&out));
    assert_eq!(op_starts(&base), 0);
    let day = &str_of(&case["now"])[..10];
    assert_eq!(claimed_end(&root, day), Value::Null);

    let out = with_op(native(&root, &base, &case), &base)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", said(&out));
    assert_eq!(op_starts(&base), 1);
    assert_eq!(claimed_end(&root, day)["by"], "owner");
}

/// A watcher pass that ends the day checks readiness and then ends it. Both
/// use the one lookup, and a proxy hands over before any.
#[test]
fn an_end_by_clock_looks_a_secret_tool_link_up_once() {
    for proxy in [true, false] {
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path().canonicalize().unwrap();
        let (case, root) = op_calendar_home(&base);
        let now = str_of(&case["now"]);
        let mut command = Command::new(env!("CARGO_BIN_EXE_careerbrew-native"));
        command
            .args(["day", "loop", "pass", "--json"])
            .current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."))
            .env_clear()
            .env("HOME", &base)
            .env(
                "CAREERBREW_HOME",
                careerbrew_vault::test_home::marked(&root),
            )
            .env("CAREERBREW_NOW", now)
            .env("CAREERBREW_ENCRYPT", "off")
            .env("CAREERBREW_NOTIFY", "off")
            .env("DO_NOT_TRACK", "1");
        if proxy {
            command.env("HTTPS_PROXY", "http://127.0.0.1:9");
        }
        let out = with_op(command, &base).output().unwrap();
        let end = claimed_end(&root, &now[..10]);
        if proxy {
            assert_eq!(out.status.code(), Some(64), "{}", said(&out));
            assert_eq!(end, Value::Null);
            assert_eq!(op_starts(&base), 0);
        } else {
            assert_eq!(end["by"], "clock", "{}", said(&out));
            assert_eq!(op_starts(&base), 1);
        }
    }
}

/// The secret tool already ran, so a link it gives that is no address is a
/// calendar error like in Python, and the end goes on. No second lookup.
#[test]
fn a_secret_tool_link_that_is_no_address_is_a_calendar_error() {
    let temp = tempfile::tempdir().unwrap();
    let base = temp.path().canonicalize().unwrap();
    let (case, root) = op_calendar_home(&base);
    std::fs::write(
        base.join("bin/op"),
        format!(
            "#!/bin/sh\necho \"$2\" >> '{}'\necho 'synthetic-not-a-link'\n",
            base.join("op.log").display()
        ),
    )
    .unwrap();
    let out = with_op(native(&root, &base, &case), &base)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", said(&out));
    assert_eq!(op_starts(&base), 1);
    let day = &str_of(&case["now"])[..10];
    assert_eq!(claimed_end(&root, day)["by"], "owner");
    let log = std::fs::read_to_string(root.join("logs/events.jsonl")).unwrap();
    let errors = log
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .filter(|row| row["event"] == "calendar.error")
        .map(|row| (row["source_kind"].clone(), row["error"].clone()))
        .collect::<Vec<_>>();
    assert!(!errors.is_empty(), "{}", said(&out));
    for (kind, error) in errors {
        assert_eq!((str_of(&kind), str_of(&error)), ("ics", "valueerror"));
    }
}
