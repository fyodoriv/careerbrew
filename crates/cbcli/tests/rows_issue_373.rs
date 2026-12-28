// Named exception to clippy.toml: a test checks that a written stamp is strict RFC 3339 (#2095).
#![allow(clippy::disallowed_methods)]
//! The PM update's learned cuts (#373), through the
//! native report, the web draft save and the `signals` command.
//! Synthetic data only.

use careerbrew_day::{
    pm_learn,
    pm_report::{self, Settings},
};
use careerbrew_vault::transfer::Context;
use careerbrew_web::acts;
use chrono::{DateTime, Datelike, NaiveDate};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    env, fs,
    os::unix::fs::{MetadataExt, PermissionsExt},
    path::{Path, PathBuf},
    process::Command,
    sync::{Mutex, MutexGuard},
};

const DAY: &str = "2026-11-02";
const NOW: &str = "2026-11-02T15:00:00-05:00";
const RAW: &str = "billing: next: reconcile amber invoices.\nOther: reviewed 4 PRs.";
const CUT: &str = "billing: next: reconcile amber invoices.";
const OTHER: &str = "Other: reviewed 4 PRs.";

struct World {
    dir: tempfile::TempDir,
    root: PathBuf,
    _env: MutexGuard<'static, ()>,
}

/// One synthetic data root. The lock keeps `cargo test` threads apart, so a
/// test drops one world before it makes the next.
fn world() -> World {
    storage(true)
}

fn storage(encrypted: bool) -> World {
    static LOCK: Mutex<()> = Mutex::new(());
    let guard = LOCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().canonicalize().unwrap();
    let root = base.join("data");
    fs::create_dir_all(root.join("day")).unwrap();
    env::set_var("HOME", &base);
    env::set_var(
        "CAREERBREW_HOME",
        careerbrew_vault::test_home::marked(&root),
    );
    env::set_var("CAREERBREW_KEY_FILE", base.join("backup.key"));
    env::set_var("CAREERBREW_EVENTS", "off");
    env::set_var("CAREERBREW_LLM", "off");
    env::set_var("CAREERBREW_ENCRYPT", if encrypted { "on" } else { "off" });
    env::set_var("CAREERBREW_NOW", NOW);
    env::set_var("DO_NOT_TRACK", "1");
    if !encrypted {
        fs::write(root.join(".plaintext"), "").unwrap();
    }
    fs::write(root.join("settings.yaml"), "timezone: America/New_York\n").unwrap();
    fs::write(root.join("profile.yaml"), "current_level: 3\n").unwrap();
    World {
        dir,
        root,
        _env: guard,
    }
}

fn weekday(day: NaiveDate) -> bool {
    day.weekday().num_days_from_monday() < 5
}

fn sample(only_other: bool, label: &str) -> Value {
    let planned = if only_other {
        json!([])
    } else {
        json!([{"title": "reconcile amber invoices", "project": label}])
    };
    json!({"day": DAY, "tomorrow": "2026-11-03",
        "done": {"Shipped": ["Reviewed 4 pull requests"]},
        "planned": [], "blockers": [],
        "details": {"done": {"Shipped": [{"kind": "github", "repo": "", "project": ""}]},
            "planned": planned}})
}

fn billing() -> Value {
    sample(false, "billing")
}

fn raw_lines(w: &World, d: &Value) -> Vec<String> {
    pm_report::lines(&w.root, d, &[], &weekday, false).unwrap()
}

fn report(w: &World, d: &Value) -> Value {
    let settings = Settings {
        title: "PM update",
        via: "email",
        to: "",
        slack_source: false,
        ladder: ("generic-swe", "senior"),
    };
    pm_report::report(&w.root, d, &settings, &[], &weekday).unwrap()
}

/// The web app's draft save (`daylog.save_pm_draft`).
fn save(text: &str) {
    let ctx = Context::from_env().unwrap();
    acts::post(&ctx, "/api/pm/draft", &json!({"day": DAY, "text": text}))
        .expect("native save")
        .expect("valid draft");
}

fn edit(w: &World, day: &str, when: &str, raw: &str, shown: &str, body: &str) {
    env::set_var("CAREERBREW_NOW", when);
    pm_learn::remember(&w.root, day, raw, shown).unwrap();
    pm_learn::record(&w.root, day, body, "web").unwrap();
}

fn cut_labels(w: &World) -> Vec<String> {
    let rules = pm_learn::rules(&w.root, None).unwrap();
    rules["cut"]
        .as_array()
        .unwrap()
        .iter()
        .map(|label| label.as_str().unwrap().to_owned())
        .collect()
}

/// Three edits that removed the second line.
fn cuts(w: &World, raw: &str) {
    for day in ["2026-10-26", "2026-10-27", "2026-10-28"] {
        edit(w, day, &format!("{day}T15:00:00-04:00"), raw, raw, CUT);
    }
    env::set_var("CAREERBREW_NOW", NOW);
    assert!(!cut_labels(w).is_empty(), "the cut lesson is not active");
}

type Snapshot = BTreeMap<PathBuf, (Vec<u8>, i64, i64, u32)>;

fn walk(dir: &Path, out: &mut Snapshot) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            walk(&path, out);
        } else {
            let meta = fs::metadata(&path).unwrap();
            let row = (
                fs::read(&path).unwrap(),
                meta.mtime(),
                meta.mtime_nsec(),
                meta.permissions().mode() & 0o7777,
            );
            out.insert(path, row);
        }
    }
}

/// Every file's bytes, time and mode.
fn snapshot(w: &World) -> Snapshot {
    let mut out = Snapshot::new();
    walk(w.dir.path(), &mut out);
    out
}

/// A report that must change no file, after one that settles the data.
fn settled(w: &World, d: &Value) -> Value {
    report(w, d);
    let before = snapshot(w);
    let pm = report(w, d);
    assert_eq!(snapshot(w), before);
    pm
}

fn candidate<'a>(pm: &'a Value, label: &str) -> &'a Value {
    pm["cut_context"]["candidates"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["label"] == label)
        .unwrap_or_else(|| panic!("no candidate {label}: {pm}"))
}

fn body(pm: &Value) -> &str {
    pm["body"].as_str().unwrap()
}

#[test]
fn a_restored_line_and_a_one_line_draft_are_not_reported_absent() {
    for only_other in [false, true] {
        let w = world();
        cuts(&w, RAW);
        let d = sample(only_other, "billing");
        let raw = raw_lines(&w, &d).join("\n");
        assert_eq!(raw, if only_other { OTHER } else { RAW });
        let initial = report(&w, &d);
        if only_other {
            // A learned cut never empties a draft of one line.
            assert_eq!(body(&initial), raw);
            let learned = pm_learn::rules(&w.root, None).unwrap();
            let lines = vec![raw.clone()];
            assert_eq!(pm_learn::apply(&lines, &BTreeSet::new(), &learned), lines);
        } else {
            assert!(!body(&initial).contains("Other:"));
            save(&raw);
            assert!(cut_labels(&w).contains(&"Other".to_owned()));
        }
        let before = snapshot(&w);
        let actual = report(&w, &d);
        assert_eq!(body(&actual), raw);
        assert!(body(&actual).contains("Other:"));
        assert_eq!(snapshot(&w), before);
        assert_eq!(actual["left_out"], json!([]), "{actual}");
    }
}

#[test]
fn a_cut_line_leaves_the_text_and_stays_reported_absent() {
    for restored in [None, Some("billing: reviewed 4 PRs.")] {
        let w = world();
        cuts(&w, RAW);
        report(&w, &billing());
        if let Some(text) = restored {
            save(text);
        }
        assert!(cut_labels(&w).contains(&"Other".to_owned()));
        let pm = report(&w, &billing());
        assert!(!body(&pm).contains("Other:"), "{pm}");
        assert_eq!(pm["left_out"], json!(["Other"]));
    }
}

#[test]
fn a_renamed_label_is_not_reported_absent() {
    for label in ["Roundup", "Équipe"] {
        let w = world();
        let renamed = RAW.replace("Other:", &format!("{label}:"));
        for day in ["2026-10-26", "2026-10-27"] {
            edit(
                &w,
                day,
                &format!("{day}T15:00:00-04:00"),
                RAW,
                RAW,
                &renamed,
            );
        }
        let rules = pm_learn::rules(&w.root, None).unwrap();
        assert_eq!(rules["rename"], json!({"Other": label}));
        env::set_var("CAREERBREW_NOW", NOW);
        let bold = renamed.replace(&format!("{label}:"), &format!("- **{label}**:"));
        for text in [&renamed, &bold] {
            report(&w, &billing());
            save(text);
            let pm = report(&w, &billing());
            assert_eq!(body(&pm), text);
            assert_eq!(pm["left_out"], json!([]), "{pm}");
        }
    }
}

fn careerbrew(args: &[&str]) -> String {
    let out = Command::new(env!("CARGO_BIN_EXE_careerbrew-native"))
        .args(args)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0), "{args:?}: {out:?}");
    String::from_utf8(out.stdout).unwrap()
}

#[test]
fn a_signal_reset_brings_the_line_back() {
    let w = world();
    cuts(&w, RAW);
    careerbrew(&["signals", "reset", "cut", "Other"]);
    let pm = report(&w, &billing());
    assert!(cut_labels(&w).is_empty());
    assert!(body(&pm).contains("Other:"), "{pm}");
    assert_eq!(pm["left_out"], json!([]));
    let resets = careerbrew_feed::read_json(&w.root, pm_learn::RESETS, json!({})).unwrap();
    assert!(resets["other"].as_str().is_some_and(|at| !at.is_empty()));
}

#[test]
fn a_report_with_no_history_is_the_raw_draft() {
    let w = world();
    let pm = report(&w, &billing());
    assert_eq!(pm["body"], RAW);
    assert_eq!(pm["draft"], RAW);
    assert_eq!(pm["left_out"], json!([]));
    let history = careerbrew_feed::read_jsonl(&w.root, pm_learn::HISTORY).unwrap();
    assert!(history.is_empty());
    assert!(pm["cut_context"]["candidates"]
        .as_array()
        .is_none_or(|rows| rows.is_empty()));
}

#[test]
fn an_agent_reading_signals_sees_no_label_or_date() {
    let w = world();
    cuts(&w, RAW);
    let output = careerbrew(&["signals", "--json"]);
    for hidden in ["Other", "billing", "recorded_at", "report_day"] {
        assert!(!output.contains(hidden), "{hidden}: {output}");
    }
    let rows: Value = serde_json::from_str(&output).unwrap();
    assert!(!rows["signals"].as_array().unwrap().is_empty(), "{output}");
}

const PM_SECRET: &str = "synthetic-pm-only-canary";

#[test]
fn repeated_reports_keep_every_file_its_time_and_mode() {
    let Some(proof) = env::var_os("PM_REPORT_PROOF") else {
        for encrypted in [false, true] {
            check_report_is_local(encrypted);
        }
        return;
    };
    let encrypted = env::var_os("PM_SEALED").is_some();
    {
        let w = storage(encrypted);
        cuts(&w, RAW);
        let history = fs::read(w.root.join(pm_learn::HISTORY)).unwrap();
        assert_eq!(history.starts_with(careerbrew_vault::MAGIC), encrypted);
        fs::create_dir_all(w.root.join("work")).unwrap();
        for (name, text) in [
            ("work/owner-notes.md", "synthetic note remains separate"),
            ("work/tasks.yaml", "tasks: []\n"),
            (
                "work/connectors.yaml",
                "connectors:\n- kind: github\n  token: keychain:pm-proof\n  user: synthetic\n",
            ),
        ] {
            careerbrew_feed::write_text(&w.root, name, text).unwrap();
        }
        careerbrew_feed::write_text(
            &w.root,
            &pm_learn::sent_relative(DAY),
            "synthetic existing sent update\n",
        )
        .unwrap();
        careerbrew_feed::write_text(
            &w.root,
            &pm_learn::receipt_relative(DAY),
            r#"{"id": "slack:C373:373.000001"}"#,
        )
        .unwrap();
        let key = w.dir.path().join("backup.key");
        if !encrypted {
            assert!(!key.try_exists().unwrap());
        }
        let first = report(&w, &billing());
        assert!(!first.to_string().contains(PM_SECRET));
        assert!(first["left_out"] == json!(["Other"]));
        let before = snapshot(&w);
        for _ in 0..3 {
            assert!(report(&w, &billing()) == first);
        }
        assert!(snapshot(&w) == before);
        if !encrypted {
            assert!(!key.try_exists().unwrap());
            // An existing key must stay unread too, even if a caller checks for it first.
            let unused = PathBuf::from(env::var_os("PM_UNUSED_KEY").unwrap());
            assert!(unused.is_file());
            env::set_var("CAREERBREW_KEY_FILE", unused);
            assert!(report(&w, &billing()) == first);
        }
    }
    fs::write(proof, "checked").unwrap();
}

// Only the child test process sees the restricted PATH and proxy settings.
fn check_report_is_local(encrypted: bool) {
    let dir = tempfile::tempdir().unwrap();
    let tools = dir.path().join("bin");
    fs::create_dir(&tools).unwrap();
    let calls = dir.path().join("calls");
    let proof = dir.path().join("proof");
    // The fake Keychain is outside the report tree so the snapshot never opens it.
    let store = dir.path().join("pm-proof.keychain");
    fs::write(&store, format!("{PM_SECRET}\n")).unwrap();
    let security = tools.join("security");
    fs::write(
        &security,
        r#"#!/bin/sh
echo called >> "$PM_CALLS"
IFS= read -r value < "$PM_KEYCHAIN"
printf '%s\n' "$value"
"#,
    )
    .unwrap();
    fs::set_permissions(&security, fs::Permissions::from_mode(0o700)).unwrap();
    let stub = tools.join("sh");
    fs::write(&stub, "#!/bin/sh\necho \"$0\" >> \"$PM_CALLS\"\nexit 1\n").unwrap();
    fs::set_permissions(&stub, fs::Permissions::from_mode(0o700)).unwrap();
    for name in [
        "bash",
        "git",
        "gh",
        "curl",
        "wget",
        "ssh",
        "secret-tool",
        "op",
        "open",
        "xdg-open",
        "osascript",
        "google-chrome",
        "chromium",
        "firefox",
        "uv",
        "python",
        "python3",
        "node",
        "npm",
        "ollama",
        "claude",
        "codex",
        "careerbrew",
    ] {
        std::os::unix::fs::symlink(&stub, tools.join(name)).unwrap();
    }
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let proxy = format!("http://{}", listener.local_addr().unwrap());
    let exe = env::current_exe().unwrap();
    #[cfg(target_os = "linux")]
    let trace = dir.path().join("report.trace");
    #[cfg(target_os = "linux")]
    let mut command = {
        let mut cmd = Command::new("/usr/bin/strace");
        cmd.args([
            "-f",
            "-qq",
            "-s",
            "4096",
            "-e",
            "signal=none",
            "-e",
            "trace=connect,sendto,execve,execveat,sendmsg,open,openat,openat2,creat",
            "-o",
        ])
        .arg(&trace)
        .arg(&exe);
        cmd
    };
    #[cfg(not(target_os = "linux"))]
    let mut command = Command::new(&exe);
    command.env_clear();
    if encrypted {
        command.env("PM_SEALED", "1");
    } else {
        let unused = dir.path().join("backup.key");
        let data = dir.path().join("empty");
        fs::create_dir(&data).unwrap();
        careerbrew_vault::synthetic::key_for_data(&data, &unused, true).unwrap();
        command.env("PM_UNUSED_KEY", unused);
    }
    let mut child = command
        .args(["--exact", std::thread::current().name().unwrap()])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .env("PATH", &tools)
        .env("BROWSER", "xdg-open")
        .env("PM_CALLS", &calls)
        .env("PM_KEYCHAIN", &store)
        .env("PM_REPORT_PROOF", &proof)
        .env("HTTP_PROXY", &proxy)
        .env("HTTPS_PROXY", &proxy)
        .env("http_proxy", &proxy)
        .env("https_proxy", &proxy)
        .spawn()
        .unwrap();
    let mut connections = 0;
    let status = loop {
        // Drain the listener after exit too, including a last fire-and-forget request.
        let finished = child.try_wait().unwrap();
        match listener.accept() {
            Ok(_) => connections += 1,
            Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                if let Some(status) = finished {
                    break status;
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            Err(err) => panic!("{err}"),
        }
    };
    #[cfg(target_os = "linux")]
    check_report_trace(&trace, &exe, encrypted);
    assert_eq!(connections, 0);
    assert!(!calls.try_exists().unwrap());
    assert!(status.success());
    assert!(fs::read_to_string(proof).unwrap() == "checked");
}

// Never print a syscall line. Arguments can include private text.
#[cfg(target_os = "linux")]
fn check_report_trace(path: &Path, exe: &Path, encrypted: bool) {
    let trace = fs::read_to_string(path).unwrap();
    let mut history = false;
    let mut key = false;
    for (index, line) in trace.lines().enumerate() {
        let (_, call) = line
            .trim_start()
            .split_once(char::is_whitespace)
            .expect("missing trace pid");
        let call = call.trim_start();
        if index == 0 {
            assert!(call.starts_with(&format!("execve(\"{}\",", exe.display())));
            continue;
        }
        // The file probes also cover failed opens, even when the caller ignores the error.
        if ["open(", "openat(", "openat2(", "creat("]
            .into_iter()
            .any(|op| call.starts_with(op))
        {
            let file = call.split('"').nth(1).expect("missing file path");
            let name = Path::new(file);
            assert!(
                !name.ends_with("pm-proof.keychain"),
                "opened the secret store"
            );
            key |= name.ends_with("backup.key");
            history |= name.ends_with("pm-edits.jsonl");
            continue;
        }
        // glibc may check the local name service cache.
        let nscd = call.starts_with("connect(")
            && call.contains("sa_family=AF_UNIX")
            && (call.contains("sun_path=\"/var/run/nscd/socket\"")
                || call.contains("sun_path=\"/run/nscd/socket\""));
        assert!(
            nscd,
            "unexpected PM report system call at line {}",
            index + 1
        );
    }
    assert!(history, "trace missed PM history");
    // The sealed case needs its vault key and proves file tracing sees it.
    assert_eq!(key, encrypted, "unexpected PM vault key access");
}

#[test]
fn a_cut_is_dated_by_its_newest_saved_edit_after_a_reset() {
    let w = world();
    for day in ["2026-10-18", "2026-10-19"] {
        edit(&w, day, "2026-10-29T15:00:00-04:00", RAW, RAW, CUT);
    }
    env::set_var("CAREERBREW_NOW", "2026-11-01T09:00:00-05:00");
    pm_learn::reset(&w.root, "Other").unwrap();
    edit(&w, "2026-10-20", "2026-11-01T15:00:00-05:00", RAW, RAW, CUT);
    edit(&w, "2026-10-21", "2026-11-02T15:00:00-05:00", RAW, RAW, CUT);
    let unrelated = format!("{CUT} Additional unrelated detail.");
    edit(
        &w,
        "2026-10-31",
        "2026-11-03T15:00:00-05:00",
        RAW,
        CUT,
        &unrelated,
    );
    env::set_var("CAREERBREW_NOW", "2026-11-04T15:00:00-05:00");
    assert!(cut_labels(&w).contains(&"Other".to_owned()));
    let pm = settled(&w, &billing());
    let other = candidate(&pm, "Other");
    let at = DateTime::parse_from_rfc3339(other["recorded_at"].as_str().unwrap()).unwrap();
    assert_eq!(at.to_rfc3339(), "2026-11-02T20:00:00+00:00");
    assert_eq!(other["report_day"], "2026-10-21");
    assert_eq!(other["date_basis"], "saved");
}

/// The first two cut rows, changed, written back as the whole history.
fn legacy(w: &World, change: impl Fn(usize, &mut serde_json::Map<String, Value>)) {
    let mut rows = careerbrew_feed::read_jsonl(&w.root, pm_learn::HISTORY).unwrap();
    rows.truncate(2);
    for (n, row) in rows.iter_mut().enumerate() {
        change(n, row.as_object_mut().unwrap());
    }
    careerbrew_feed::write_jsonl(&w.root, pm_learn::HISTORY, &rows).unwrap();
    assert!(cut_labels(w).contains(&"Other".to_owned()));
}

#[test]
fn old_rows_without_a_saved_time_are_dated_by_their_report_day() {
    for saved in [None, Some("not-a-time"), Some("2026-10-27T15:00:00")] {
        let w = world();
        cuts(&w, RAW);
        legacy(&w, |_, row| {
            row.remove("saved");
            if let Some(saved) = saved {
                row.insert("saved".into(), json!(saved));
            }
        });
        let pm = settled(&w, &billing());
        let other = candidate(&pm, "Other");
        assert_eq!(other["recorded_at"], Value::Null, "{saved:?}");
        assert_eq!(other["date_basis"], "report-day");
        assert!(["2026-10-26", "2026-10-27"].contains(&other["report_day"].as_str().unwrap()));
    }
    let w = world();
    cuts(&w, RAW);
    legacy(&w, |n, row| {
        row.remove("saved");
        if n == 0 {
            row.insert("day".into(), json!("invalid-day"));
        } else {
            row.remove("day");
        }
    });
    let pm = settled(&w, &billing());
    let other = candidate(&pm, "Other");
    assert_eq!(other["recorded_at"], Value::Null);
    assert_eq!(other["report_day"], Value::Null);
    assert_eq!(other["date_basis"], "unavailable");
}

#[test]
fn a_saved_text_reports_a_label_absent_only_when_it_really_lacks_it() {
    for text in [
        OTHER,
        "+ Other: reviewed 4 PRs.",
        "- **Other**: reviewed 4 PRs.",
        "• _Other_: reviewed 4 PRs.",
        "oThEr: reviewed 4 PRs.",
        "Different: reviewed 4 PRs.",
        "[Other](https://example.com): reviewed 4 PRs.",
        "# Other: reviewed 4 PRs.",
        "> Other: reviewed 4 PRs.",
        "```text\nOther: reviewed 4 PRs.\n```",
        "1. Other: reviewed 4 PRs.",
        "an unlabelled nonblank paragraph",
    ] {
        let w = world();
        cuts(&w, RAW);
        report(&w, &billing());
        save(&format!("{CUT}\n{text}"));
        assert!(cut_labels(&w).contains(&"Other".to_owned()), "{text}");
        let pm = report(&w, &billing());
        candidate(&pm, "Other");
        let expected = if text.starts_with("Different:") {
            json!(["Other"])
        } else {
            json!([])
        };
        assert_eq!(pm["left_out"], expected, "{text}");
    }
}

#[test]
fn a_saved_unicode_label_is_not_reported_absent() {
    let raw = RAW.replace("Other:", "Équipe:");
    for label in ["Équipe", "ÉQUIPE", "E\u{301}quipe"] {
        let w = world();
        let mut d = billing();
        d["details"]["done"]["Shipped"][0]["project"] = json!("Équipe");
        cuts(&w, &raw);
        assert_eq!(raw_lines(&w, &d).join("\n"), raw);
        report(&w, &d);
        save(&raw.replace("Équipe:", &format!("{label}:")));
        assert!(cut_labels(&w).contains(&"Équipe".to_owned()), "{label}");
        let pm = report(&w, &d);
        candidate(&pm, "Équipe");
        assert_eq!(pm["left_out"], json!([]), "{label}: {pm}");
    }
}
