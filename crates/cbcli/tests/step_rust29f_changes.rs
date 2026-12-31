//! The start's refresh after a change of the shipped company data (#1835):
//! parity with the Python CLI in synthetic homes.
mod common;
// Refresh supplies its own comparison for clock and usage fields.
#[allow(dead_code)]
#[path = "common/model.rs"]
mod model;
#[allow(dead_code)]
#[path = "common/oracle.rs"]
mod oracle;
#[allow(dead_code)]
#[path = "common/refresh.rs"]
mod refresh;

use careerbrew_vault::canon::Canon;
use common::*;
use refresh::*;
use std::{net::TcpListener, time::Duration};

const NOW: &str = "2026-11-30T09:00:00";
const PLAIN: (&str, &str) = (".plaintext", "");
const ARGS: &[&str] = &["start", "--no-watch", "--no-web"];

/// A home whose console script names the checkout the binary came from:
/// a recording runs the pinned Python in another one.
fn started(setup: Setup) -> Home {
    let mut h = home(setup, false);
    native_checkout(&mut h);
    h
}

/// Edit the stored `changes` snapshot, as an upgrade of the shipped
/// knowledge leaves it behind.
fn edit_snapshot(h: &Home, edit: impl FnOnce(&mut serde_json::Value)) {
    let keys = |create| {
        careerbrew_vault::synthetic::key_for_data(&h.data, std::path::Path::new(&h.key), create)
    };
    let store =
        careerbrew_vault::store::Store::new(&h.data, !h.data.join(".plaintext").exists(), &keys);
    let path = h.data.join("changes/snapshot.json");
    let text = store.read_text(&path, None, false).unwrap().unwrap();
    let mut value = serde_json::from_str(&text).unwrap();
    edit(&mut value);
    store.write_text(&path, &value.to_string()).unwrap();
}

/// One company changed, one added and one removed since the snapshot.
fn move_companies(snapshot: &mut serde_json::Value) {
    let companies = snapshot["companies"].as_object_mut().unwrap();
    let ids: Vec<String> = companies.keys().take(2).cloned().collect();
    companies.insert(ids[0].clone(), "0000000000000000".into());
    companies.remove(&ids[1]);
    companies.insert("zz-synthetic".into(), "1111111111111111".into());
}

fn saved_text(h: &Home, rel: &str) -> String {
    let key = std::fs::read_to_string(&h.key).ok();
    let bytes = std::fs::read(h.data.join(rel)).unwrap();
    let text = careerbrew_vault::open(key.as_deref().map(str::trim), &bytes).unwrap();
    String::from_utf8(text).unwrap()
}

fn prep_marks(h: &Home) -> serde_json::Value {
    serde_json::from_str(&saved_text(h, "prep/stale.json")).unwrap()
}

/// The refresh marks prep stale even when today's log already exists.
#[test]
fn a_company_change_marks_prep_stale_on_start() {
    strict(NOW);
    for (id, files) in [
        ("rust29f-company-plain", &[PLAIN][..]),
        ("rust29f-company-sealed", &[][..]),
    ] {
        let h = started(Setup {
            id,
            cli: &[ARGS],
            files,
        });
        // The refresh rebuilds a missing plan but keeps a populated one.
        let keys = |create| {
            careerbrew_vault::synthetic::key_for_data(&h.data, std::path::Path::new(&h.key), create)
        };
        let store = careerbrew_vault::store::Store::new(&h.data, files.is_empty(), &keys);
        let read = |rel| serde_json::from_str::<serde_json::Value>(&saved_text(&h, rel)).unwrap();
        let inbox_path = "day/inbox.json";
        let plan_path = "day/plan-2026-11-30.json";
        let mut inbox = read(inbox_path);
        let goal = inbox["items"][0]["id"].as_str().unwrap().to_owned();
        inbox["items"][0]["id"] = "retired-goal".into();
        std::fs::remove_file(h.data.join(plan_path)).unwrap();
        store
            .write_text(&h.data.join(inbox_path), &inbox.to_string())
            .unwrap();
        store
            .write_text(
                &h.data.join("day/log-2026-11-30.md"),
                "# Previous work log\n",
            )
            .unwrap();
        edit_snapshot(&h, move_companies);
        age_cursors(&h);
        let want = run(&h, ARGS, &Side::Native, false);
        assert_eq!(want.code, Some(0), "{id}: {want:?}");
        assert!(
            want.events.iter().any(|e| e.contains("changes.pivot")),
            "{id}: {:?}",
            want.events
        );
        assert!(want.stdout.contains("start: ok"), "{id}: {}", want.stdout);
        let inbox = read(inbox_path);
        assert_eq!(inbox["items"][0]["id"], goal);
        assert!(inbox["items"]
            .as_array()
            .unwrap()
            .iter()
            .all(|row| row["id"] != "retired-goal"));
        let log = saved_text(&h, "day/log-2026-11-30.md");
        assert!(log.starts_with("# Work log 2026-11-30\n"));
        assert!(log.contains("\n## Done today\n"));
        let plan = read(plan_path);
        assert_eq!(plan["day"], "2026-11-30");
        assert!(plan["schedule"].is_array() && plan["unplaced"].is_array());
        let marks = prep_marks(&h);
        assert_eq!(marks.as_object().unwrap().len(), 2, "{id}: {marks}");
        for change in ["company changed", "company added"] {
            assert!(marks
                .as_object()
                .unwrap()
                .values()
                .any(|mark| mark["reason"] == change));
        }
    }
}

/// The start after that one serves the home with the pivot rows in it.
#[test]
fn a_start_after_a_company_change_keeps_stale_marks() {
    strict(NOW);
    let h = started(Setup {
        id: "rust29f-company-again",
        cli: &[ARGS],
        files: &[PLAIN],
    });
    edit_snapshot(&h, move_companies);
    age_cursors(&h);
    let first = run(&h, ARGS, &Side::Native, false);
    assert_eq!(first.code, Some(0), "{first:?}");
    let marks = prep_marks(&h);
    age_cursors(&h);
    let again = run(&h, ARGS, &Side::Native, false);
    assert_eq!(again.code, Some(0), "{again:?}");
    assert!(!again.events.iter().any(|e| e.contains("changes.pivot")));
    assert_eq!(prep_marks(&h), marks);
}

#[test]
fn a_failed_strategy_write_keeps_the_company_change_due() {
    use std::{fs, os::unix::fs::PermissionsExt};

    strict(NOW);
    let h = started(Setup {
        id: "rust29f-company-strategy",
        cli: &[ARGS],
        files: &[PLAIN],
    });
    plant(
        &h,
        &[
            (
                "career-ops/reports/007-synthetic-co.md",
                "# Evaluation: Synthetic Co \u{2014} Staff Engineer\n**Score:** 4/5\n",
            ),
            ("out/strategy.md", "old"),
        ],
    );
    edit_snapshot(&h, move_companies);
    age_cursors(&h);
    let snapshot = h.data.join("changes/snapshot.json");
    let before = fs::read(&snapshot).unwrap();
    let page = h.data.join("out/strategy.md");
    // The mode passes the read-only preflight but denies the owner's write.
    fs::set_permissions(&page, fs::Permissions::from_mode(0o466)).unwrap();
    let output = observe_current(&h, ARGS, &Side::Native);
    fs::set_permissions(&page, fs::Permissions::from_mode(0o600)).unwrap();
    assert_eq!(output.code, Some(0), "{output:?}");
    assert!(output.stdout.contains("start: ok"), "{output:?}");
    assert_eq!(fs::read_to_string(&page).unwrap(), "old");
    assert_eq!(fs::read(&snapshot).unwrap(), before);
    let events = fs::read_to_string(h.data.join("logs/events.jsonl")).unwrap();
    assert!(
        events.lines().any(|line| {
            let row: serde_json::Value = serde_json::from_str(line).unwrap();
            row["event"] == "day.source.error"
                && row["source_kind"] == "changes"
                && row["error"] == "permissionerror"
        }),
        "{events}"
    );
    let cursors: serde_json::Value =
        serde_json::from_slice(&fs::read(h.data.join("day/cursors.json")).unwrap()).unwrap();
    assert_eq!(cursors["changes"]["ok"], false, "{cursors}");
    assert_eq!(cursors["changes"]["error"], "PermissionError", "{cursors}");
    age_cursors(&h);
    let retry = observe_current(&h, ARGS, &Side::Native);
    assert_eq!(retry.code, Some(0), "{retry:?}");
    assert_ne!(fs::read(snapshot).unwrap(), before);
    assert_ne!(fs::read_to_string(page).unwrap(), "old");
    assert_eq!(prep_marks(&h).as_object().unwrap().len(), 2);
}

#[test]
fn a_failed_prep_write_leaves_the_change_for_the_next_check() {
    use std::os::unix::fs::PermissionsExt;

    strict(NOW);
    let h = started(Setup {
        id: "changes-retry-prep",
        cli: &[],
        files: &[PLAIN],
    });
    let args = &["changes"];
    let check = || observe_current(&h, args, &Side::Native);
    assert_eq!(check().code, Some(0));
    edit_snapshot(&h, move_companies);
    let snapshot = h.data.join("changes/snapshot.json");
    let before = std::fs::read(&snapshot).unwrap();
    let dir = h.data.join("prep");
    std::fs::create_dir_all(&dir).unwrap();
    let permissions = |mode| std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(mode));
    permissions(0o500).unwrap();
    let failed = check();
    permissions(0o700).unwrap();
    assert_eq!(failed.code, Some(2), "{failed:?}");
    assert!(failed
        .stdout
        .contains("could not save changes and prep marks"));
    assert_eq!(std::fs::read(&snapshot).unwrap(), before);

    let retry = check();
    assert_eq!(retry.code, Some(0), "{retry:?}");
    assert!(retry.stdout.contains("prep marked stale"));
    assert_eq!(prep_marks(&h).as_object().unwrap().len(), 2);
    assert_ne!(std::fs::read(snapshot).unwrap(), before);
}

#[test]
fn overlapping_watch_and_fetch_keep_the_snapshot_and_both_marks() {
    use serde_json::{json, Value};
    use std::{
        fs,
        process::{Command, Stdio},
        time::Duration,
    };

    strict(NOW);
    let h = started(Setup {
        id: "changes-overlap",
        cli: &[],
        files: &[PLAIN],
    });
    let init = run(&h, ARGS, &Side::Native, false);
    assert_eq!(init.code, Some(0), "{init:?}");
    age_cursors(&h);
    let source = fs::read_dir(repo().join("knowledge/companies"))
        .unwrap()
        .filter_map(Result::ok)
        .filter_map(|entry| fs::read_to_string(entry.path()).ok())
        .filter_map(|text| careerbrew_setup::value::yaml_read(&text).ok())
        .find_map(|record| {
            let company = record["id"].as_str()?;
            let source = record["remote_policy"]["sources"][0].as_str()?;
            Some((company.to_owned(), source.to_owned()))
        })
        .unwrap();
    edit_snapshot(&h, |snapshot| {
        let companies = snapshot["companies"].as_object_mut().unwrap();
        let (_, hash) = companies
            .iter_mut()
            .find(|(id, _)| **id != source.0)
            .unwrap();
        *hash = "old".into();
        snapshot["pages"] = json!({source.1: "old"});
    });

    let lock = fs::File::open(h.data.join("changes")).unwrap();
    lock.lock().unwrap();
    let launch = |args: &[&str]| {
        let mut command = Command::new(BIN);
        base(&mut command, &h);
        command
            .args(args)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap()
    };
    let mut watch = launch(&["day", "watch", "once"]);
    let mut fetch = launch(&["changes", "--fetch"]);
    std::thread::sleep(Duration::from_millis(500));
    let watch_waited = watch.try_wait().unwrap().is_none();
    let fetch_waited = fetch.try_wait().unwrap().is_none();
    drop(lock);
    for child in [watch, fetch] {
        let out = child.wait_with_output().unwrap();
        assert!(out.status.success(), "{out:?}");
    }
    assert!(
        watch_waited && fetch_waited,
        "both commands must wait for the same lock"
    );

    let after: Value =
        serde_json::from_str(&fs::read_to_string(h.data.join("changes/snapshot.json")).unwrap())
            .unwrap();
    assert_eq!(after["pages"], json!({}), "{after}");
    let marks = prep_marks(&h);
    for reason in ["company changed", "page removed"] {
        assert!(
            marks
                .as_object()
                .unwrap()
                .values()
                .any(|mark| mark["reason"] == reason),
            "{marks}"
        );
    }
    let events = fs::read_to_string(h.data.join("changes/events.jsonl")).unwrap();
    assert_eq!(events.lines().count(), 2, "{events}");
}

/// The row id holds no time, so a second change of one company on the same
/// day adds no result: `day watch once` counts 0 and keeps the log.
#[test]
fn a_second_company_change_on_one_day_counts_no_new_result() {
    strict(NOW);
    let once: &[&str] = &["day", "watch", "once"];
    let h = started(Setup {
        id: "rust29f-company-twice",
        cli: &[ARGS],
        files: &[PLAIN],
    });
    edit_snapshot(&h, move_companies);
    age_cursors(&h);
    let first = run(&h, once, &Side::Native, false);
    assert_eq!(first.code, Some(0), "{first:?}");
    assert!(first.events.iter().any(|e| e.contains("changes.pivot")));
    edit_snapshot(&h, |snapshot| {
        let companies = snapshot["companies"].as_object_mut().unwrap();
        let id = companies.keys().next().unwrap().clone();
        companies.insert(id, "0000000000000000".into());
    });
    age_cursors(&h);
    let again = run(&h, once, &Side::Native, false);
    assert!(
        again.stdout.starts_with("cycle: 0 new result(s), "),
        "{}",
        again.stdout
    );
    assert_eq!(again.code, Some(0), "{again:?}");
    assert!(again.events.iter().any(|e| e.contains("changes.pivot")));
    let rows = |rel| {
        saved_text(&h, rel)
            .lines()
            .map(|line| serde_json::from_str::<serde_json::Value>(line).unwrap())
            .collect::<Vec<_>>()
    };
    let events = rows("changes/events.jsonl");
    let results = rows("day/2026-11-30.jsonl");
    let pivots: Vec<_> = results
        .iter()
        .filter(|r| r["kind"] == "pivot" && r["source"] == "changes")
        .collect();
    assert_eq!(events.len(), 4);
    assert_eq!(pivots.len(), 3);
    for event in &events {
        assert_eq!(event["kind"], "company");
        let prefix = format!("pivot:company:{}:", event["id"].as_str().unwrap());
        assert_eq!(
            pivots
                .iter()
                .filter(|row| row["id"].as_str().unwrap().starts_with(&prefix))
                .count(),
            1
        );
    }
}

/// One watcher turn on each side: the native loop's and `watch.turn`. It
/// prints nothing on success, so the files and events are the result.
fn one_turn(h: &Home, side: &Side) -> Observed {
    restore(h);
    let mut cmd = match side {
        Side::Native => {
            let mut cmd = std::process::Command::new(BIN);
            cmd.args(["__day-watch", "--interval=1", "--turns=1"]);
            cmd
        }
        _ => {
            let mut cmd = std::process::Command::new(repo().join(".venv/bin/python"));
            cmd.args(["-m", "careerbrew.day.watch", "--turn", "--interval=1"]);
            cmd
        }
    };
    base(&mut cmd, h);
    if matches!(side, Side::Python) {
        cmd.env("CAREERBREW_NATIVE", "off");
    }
    // A turn that hands over in the loop is never counted, so the loop
    // would not end by itself.
    cmd.stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    let mut child = cmd.spawn().unwrap();
    let ends = std::time::Instant::now() + std::time::Duration::from_secs(120);
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        if std::time::Instant::now() > ends {
            child.kill().unwrap();
            break child.wait().unwrap();
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    };
    let events = std::fs::read_to_string(h.data.join("logs/events.jsonl"))
        .unwrap_or_default()
        .lines()
        .filter(|row| !row.contains("day.watch."))
        .map(|row| mask_event(&normalize(row)))
        .collect();
    Observed {
        code: status.code(),
        stdout: String::new(),
        files: turn_files(h),
        events,
    }
}

/// A random project id, or a creation time, in the form both writers use.
/// Any other value stays, so the comparison shows it.
fn stamped(name: &str, value: &str) -> bool {
    match name {
        "incarnation_id" => value.len() == 32 && value.bytes().all(|c| c.is_ascii_hexdigit()),
        "created_at" => {
            let at = value.trim_matches('\'');
            at.len() == 25
                && at.ends_with("+00:00")
                && careerbrew_vault::clock::aware_at(at).is_some()
        }
        _ => false,
    }
}

/// The files without the loop's own bookkeeping, which a single Python turn
/// does not write: its two locks, its pid, start time and code stamp.
fn turn_files(h: &Home) -> Vec<String> {
    let mut files = masked_files(h);
    files.retain(|line| {
        !["day/watch.lock ", "day/watch.loop.lock "]
            .iter()
            .any(|lock| line.starts_with(lock))
    });
    for line in &mut files {
        let Some(json) = line.strip_prefix("day/watch.json {") else {
            continue;
        };
        let mut state: serde_json::Value = serde_json::from_str(&format!("{{{json}")).unwrap();
        let fields = state.as_object_mut().unwrap();
        for name in ["code_stamp", "pid", "started_at"] {
            fields.remove(name);
        }
        *line = format!("day/watch.json {state}");
    }
    // The weekly numbers file, outside the data folder: its whole text, but
    // for the version of the side that wrote it and the measured CPU time.
    for entry in std::fs::read_dir(h.home.join("weekly"))
        .into_iter()
        .flatten()
    {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let mut text = std::fs::read_to_string(&path).unwrap();
        if let Some(at) = text.find("\"version\": \"") {
            let start = at + "\"version\": \"".len();
            let end = start + text[start..].find('"').unwrap();
            text.replace_range(start..end, "*");
        }
        if let Some(at) = text.find("\"watcher_cpu_p95_ms\": ") {
            let start = at + "\"watcher_cpu_p95_ms\": ".len();
            let end = start + text[start..].find([',', '\n']).unwrap();
            text.replace_range(start..end, "*");
        }
        files.push(format!("weekly/{name} {text}"));
    }
    // A new project holds a random id and its creation time: compare its
    // text without those two values.
    for line in &mut files {
        if !line.starts_with("work/projects.yaml ") {
            continue;
        }
        let text = std::fs::read_to_string(h.data.join("work/projects.yaml")).unwrap();
        let kept: Vec<&str> = text
            .lines()
            .map(|row| match row.split_once(": ") {
                Some((name, value)) if stamped(name.trim_start(), value) => name,
                _ => row,
            })
            .collect();
        *line = format!("work/projects.yaml {}", kept.join("\n"));
    }
    // A review row holds the watcher's measured CPU time: compare the rows
    // themselves, without that value.
    for line in &mut files {
        if !line.starts_with("review.jsonl ") {
            continue;
        }
        let rows: Vec<serde_json::Value> = std::fs::read_to_string(h.data.join("review.jsonl"))
            .unwrap()
            .lines()
            .map(|row| {
                let mut row: serde_json::Value = serde_json::from_str(row).unwrap();
                let cpu = &mut row["values"]["watcher_cpu_ms"];
                if !cpu.is_null() {
                    *cpu = "*".into();
                }
                row
            })
            .collect();
        *line = format!("review.jsonl {}", serde_json::Value::from(rows));
    }
    files
}

fn same_turn(h: &Home, label: &str) {
    same_turn_except(h, label, &[]);
}

fn same_turn_except(h: &Home, label: &str, native_files: &[&str]) {
    let start = oracle::start_with(h, &["day", "watch", "once"], |name, text| {
        if !matches!(name, "day/watch.json" | "day/cursors.json") {
            return text;
        }
        let mut value = serde_json::from_str(&text).unwrap();
        mask_json(&mut value);
        value.to_string()
    });
    let mut want = oracle::answer(&format!("turn/{label}"), serde_json::json!(start), || {
        oracle::result(&one_turn(h, &Side::Python))
    });
    let direct = one_turn(h, &Side::Native);
    assert!(
        direct.events.iter().any(|e| e.contains("day.cycle")),
        "{label}: no cycle"
    );
    let mut got = oracle::result(&direct);
    if !native_files.is_empty() {
        for result in [&mut got, &mut want] {
            result["files"].as_array_mut().unwrap().retain(|row| {
                let path = row.as_str().unwrap().split_once(' ').unwrap().0;
                !native_files.contains(&path)
            });
        }
    }
    assert_eq!(got, want, "{label}: the turn natively");
}

/// `day/watch.json` as compact JSON, sealed or not.
fn state_text(h: &Home) -> String {
    let mut text = String::new();
    edit_state(h, |state| {
        text = serde_json::to_string(state).unwrap();
    });
    text
}

/// Edit `day/watch.json`, sealed or not.
fn edit_state(h: &Home, edit: impl FnOnce(&mut serde_json::Map<String, serde_json::Value>)) {
    let path = h.data.join("day/watch.json");
    let keys = |create| {
        careerbrew_vault::synthetic::key_for_data(&h.data, std::path::Path::new(&h.key), create)
    };
    let store =
        careerbrew_vault::store::Store::new(&h.data, !h.data.join(".plaintext").exists(), &keys);
    let text = store.read_text(&path, None, false).unwrap().unwrap();
    let mut state: serde_json::Value = serde_json::from_str(&text).unwrap();
    edit(state.as_object_mut().unwrap());
    store.write_text(&path, &state.to_string()).unwrap();
}

const TASKS: &str = "tasks:\n- id: t1\n  title: Ship the parser cleanup\n  status: open\n  impact: 4\n  est: 2\n  source: user\n";
const SHIPPED: &str = "{\"id\": \"pr:example/app#7\", \"at\": \"2026-11-30T08:10:00\", \"kind\": \"pr\", \"title\": \"Ship the parser cleanup\", \"source\": \"evidence\", \"origin\": \"user\"}\n";

/// A company change on a work day: the watcher marks prep stale, rebuilds
/// the inbox and the saved log, and keeps the day's plan; the next turn
/// works beside the pivot rows.
#[test]
fn a_work_turn_marks_company_prep_stale() {
    strict(NOW);
    for (id, files, results) in [
        ("rust29f-work-plain", &[PLAIN][..], Some(SHIPPED)),
        ("rust29f-work-sealed", &[][..], None),
    ] {
        let h = started(Setup {
            id,
            cli: &[ARGS],
            files,
        });
        // Added after the start: a replay builds that home natively, and a
        // native start does not serve tasks.
        let mut inputs = vec![("work/tasks.yaml", TASKS)];
        inputs.extend(results.map(|rows| ("day/2026-11-30.jsonl", rows)));
        for (rel, text) in inputs {
            let path = h.data.join(rel);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        // On, without starting a watcher.
        edit_state(&h, |state| {
            state.insert("state".into(), "on".into());
        });
        edit_snapshot(&h, move_companies);
        age_cursors(&h);
        let first = one_turn(&h, &Side::Native);
        assert_eq!(first.code, Some(0), "{first:?}");
        assert!(
            first.events.iter().any(|e| e.contains("changes.pivot")),
            "{id}: {:?}",
            first.events
        );
        let marks = prep_marks(&h);
        assert_eq!(marks.as_object().unwrap().len(), 2, "{id}: {marks}");
        // The loop's pid, start time and lock differ on every run.
        edit_state(&h, |state| {
            for name in ["code_stamp", "pid", "started_at"] {
                state.remove(name);
            }
        });
        std::fs::remove_file(h.data.join("day/watch.loop.lock")).unwrap();
        age_cursors(&h);
        let again = one_turn(&h, &Side::Native);
        assert_eq!(again.code, Some(0), "{again:?}");
        assert!(!again.events.iter().any(|e| e.contains("changes.pivot")));
        assert_eq!(prep_marks(&h), marks);
    }
}

/// Older code could store one evidence id twice. The turn keeps the last copy.
#[test]
fn a_work_turn_with_an_evidence_id_kept_twice_is_like_python() {
    strict(NOW);
    let h = started(Setup {
        id: "rust29f-work-twice",
        cli: &[ARGS],
        files: &[PLAIN],
    });
    let row = |title: &str| {
        format!("{{\"id\": \"e1\", \"at\": \"2026-11-30T08:00:00+00:00\", \"kind\": \"feed\", \"title\": \"{title}\"}}\n")
    };
    for (rel, text) in [
        ("work/tasks.yaml", TASKS.to_owned()),
        ("work/evidence.jsonl", row("First copy") + &row("Last copy")),
    ] {
        let path = h.data.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    // On, without starting a watcher.
    edit_state(&h, |state| {
        state.insert("state".into(), "on".into());
    });
    age_cursors(&h);
    same_turn(&h, "rust29f-work-twice");
    one_turn(&h, &Side::Native);
    let kept = std::fs::read_to_string(h.data.join("work/evidence.jsonl")).unwrap();
    assert!(
        kept.contains("Last copy") && !kept.contains("First copy"),
        "{kept}"
    );
}

const GIT_SOURCE: &str =
    "sources:\n- {kind: git, path: ~/sample-repo, authors: [sample@example.invalid]}\n";

/// A home with a source and no task, goal or project takes the work turn too.
#[test]
fn a_turn_with_a_source_and_no_work_is_like_python() {
    strict(NOW);
    let h = started(Setup {
        id: "rust29f-nowork-git",
        cli: &[ARGS],
        files: &[PLAIN],
    });
    let path = h.data.join("work/sources.yaml");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, GIT_SOURCE).unwrap();
    git_home(&h);
    edit_state(&h, |state| {
        state.insert("state".into(), "on".into());
    });
    age_cursors(&h);
    same_turn(&h, "rust29f-nowork-git");
}

/// A refused calendar starts neither Python nor Git. The first turn, with
/// no such calendar, shows that the stand-in sees the calls.
#[test]
fn a_refused_turn_starts_neither_git_nor_python() {
    strict(NOW);
    let mut h = started(Setup {
        id: "rust29f-nowork-handed",
        cli: &[ARGS],
        files: &[PLAIN],
    });
    let sources = h.data.join("work/sources.yaml");
    std::fs::create_dir_all(sources.parent().unwrap()).unwrap();
    std::fs::write(sources, GIT_SOURCE).unwrap();
    git_home(&h);
    edit_state(&h, |state| {
        state.insert("state".into(), "on".into());
    });
    age_cursors(&h);
    let log = h.home.join("git-calls");
    let body = format!("echo \"$@\" >> '{}'\nexit 1", log.display());
    // A regression to fallback must stop the watcher and leave a marker.
    let marker = h.home.join("handed");
    let stop = format!("echo handed > '{}'\nkill -TERM $PPID", marker.display());
    fake_tools(&mut h, &[("git", &body), ("stand-in", &stop)]);
    let stand_in = h._dir.path().join("fake-bin/stand-in");
    with_env(
        &mut h,
        "CAREERBREW_NATIVE_PYTHON",
        &stand_in.to_string_lossy(),
    );
    let served = one_turn(&h, &Side::Native);
    let calls = std::fs::read_to_string(&log).unwrap_or_default();
    assert!(!calls.is_empty(), "{:?}", served.events);
    // This calendar kind is unsupported. The cursor is new, so the cycle
    // does not read it: the check of the day's plan does. The first turn's
    // writes go first: its Git calls, its plan and its evidence cursor.
    restore(&h);
    std::fs::create_dir_all(h.data.join("day")).unwrap();
    std::fs::write(
        h.data.join("day/calendars.yaml"),
        "calendars:\n- kind: sample\n",
    )
    .unwrap();
    fresh_calendar_cursor(&h);
    let mut cmd = std::process::Command::new(BIN);
    base(&mut cmd, &h);
    let refused = cmd
        .args(["__day-watch", "--interval=1", "--turns=1"])
        .output()
        .unwrap();
    assert!(refused.status.success(), "{refused:?}");
    assert!(
        String::from_utf8_lossy(&refused.stdout).contains("refused: this input is not supported."),
        "{refused:?}"
    );
    assert!(!marker.exists());
    assert_eq!(std::fs::read_to_string(&log).unwrap_or_default(), "");
}

/// The calendar source ran just now, in the saved state and its copy.
fn fresh_calendar_cursor(h: &Home) {
    let keys = |create| {
        careerbrew_vault::synthetic::key_for_data(&h.data, std::path::Path::new(&h.key), create)
    };
    let store =
        careerbrew_vault::store::Store::new(&h.data, !h.data.join(".plaintext").exists(), &keys);
    let path = h.data.join("day/cursors.json");
    let text = store.read_text(&path, None, false).unwrap().unwrap();
    let mut cursors: serde_json::Value = serde_json::from_str(&text).unwrap();
    cursors["calendar"]["at"] = chrono::Utc::now()
        .format("%Y-%m-%dT%H:%M:%S")
        .to_string()
        .into();
    store.write_text(&path, &cursors.to_string()).unwrap();
    keep(h);
}

/// A corporate machine plans no job-hunt study, in a turn too.
#[test]
fn a_work_turn_on_a_corporate_machine_is_like_python() {
    strict(NOW);
    for (id, goals) in [
        (
            "rust29f-work-corporate",
            "queue:\n- {id: g1, kind: interview, title: Synthetic loop, date: '2026-12-20', minutes_per_day: 90}\n",
        ),
        (
            "rust29f-work-corporate-learn",
            "queue:\n- {id: g1, kind: learn, title: Synthetic graphs, topics: [graphs], minutes_per_day: 90}\n",
        ),
        (
            "rust29f-work-corporate-search",
            "queue:\n- {id: g1, kind: job-search, title: Synthetic search, minutes_per_day: 90}\n",
        ),
    ] {
        let h = started(Setup {
            id,
            cli: &[ARGS],
            files: &[PLAIN],
        });
        for (rel, text) in [
            ("machine.yaml", "role: corporate\n"),
            ("work/tasks.yaml", TASKS),
            ("goals.yaml", goals),
        ] {
            let path = h.data.join(rel);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        keep(&h);
        edit_state(&h, |state| {
            state.insert("state".into(), "on".into());
        });
        age_cursors(&h);
        same_turn(&h, id);
    }
}

/// The evidence step collects a local repository. The next turn reads the
/// cache; a turn without the cache collects again and finds nothing new.
#[test]
fn a_work_turn_with_a_git_source_is_like_python() {
    strict(NOW);
    let h = started(Setup {
        id: "rust29f-work-git",
        cli: &[ARGS],
        files: &[PLAIN],
    });
    for (rel, text) in [
        ("work/tasks.yaml", TASKS),
        ("work/sources.yaml", GIT_SOURCE),
    ] {
        let path = h.data.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    git_home(&h);
    // On, without starting a watcher.
    edit_state(&h, |state| {
        state.insert("state".into(), "on".into());
    });
    age_cursors(&h);
    same_turn(&h, "rust29f-work-git");
    let first = one_turn(&h, &Side::Native);
    assert!(
        first.events.iter().any(|e| e.contains("work.collect")),
        "{:?}",
        first.events
    );
    // The loop's pid, start time and lock differ on every run.
    edit_state(&h, |state| {
        for name in ["code_stamp", "pid", "started_at"] {
            state.remove(name);
        }
    });
    std::fs::remove_file(h.data.join("day/watch.loop.lock")).unwrap();
    let evidence = std::fs::read_to_string(h.data.join("work/evidence.jsonl")).unwrap();
    assert!(evidence.contains("a side change"), "{evidence}");
    assert!(
        !evidence.contains("another author") && !evidence.contains("Merge the side"),
        "{evidence}"
    );
    age_cursors(&h);
    let cache = cache_entries(&h);
    assert!(!cache.is_empty());
    let cached = one_turn(&h, &Side::Native);
    assert!(
        cached.events.iter().any(|e| e.contains("work.collect"))
            && !cached
                .events
                .iter()
                .any(|e| e.contains("work.collect.error")),
        "{:?}",
        cached.events
    );
    // A miss would write the entry again, with a new time.
    assert_eq!(cache_entries(&h), cache, "the turn reads the cache");
    restore(&h);
    // A cache file name hashes the temporary repository path, so it would
    // change the signature of the recorded case on every run.
    std::fs::remove_dir_all(h.data.join("cache")).unwrap();
    age_cursors(&h);
    same_turn(&h, "rust29f-work-git-again");
}

/// Each cache file with its bytes.
fn cache_entries(h: &Home) -> Vec<(std::ffi::OsString, Vec<u8>)> {
    let mut entries: Vec<_> = std::fs::read_dir(h.data.join("cache"))
        .unwrap()
        .map(|entry| {
            let entry = entry.unwrap();
            (entry.file_name(), std::fs::read(entry.path()).unwrap())
        })
        .collect();
    entries.sort();
    entries
}

const CALENDARS: &str = "calendars:\n- kind: ics\n  path: ~/work.ics\n- kind: ics\n  path: ~/work.ics\n  me: ['  Me@Example.INVALID ', '']\n- kind: ics\n  path: ~/gone.ics\n";
const MEETINGS: &str = "BEGIN:VCALENDAR\nVERSION:2.0\nBEGIN:VEVENT\nUID:u1\nSUMMARY:Sample sync\nDTSTART:20261130T070000\nDTEND:20261130T073000\nEND:VEVENT\nBEGIN:VEVENT\nSUMMARY:Dentist\nCLASS:PRIVATE\nDTSTART:20261130T073000\nDTEND:20261130T080000\nEND:VEVENT\nBEGIN:VEVENT\nUID:u3\nSUMMARY:Weekly review\nRRULE:FREQ=WEEKLY\nORGANIZER:mailto:me@example.invalid\nDTSTART:20261123T080000\nDTEND:20261123T083000\nEND:VEVENT\nBEGIN:VEVENT\nUID:u5\nSUMMARY:Ends now\nDTSTART:20261130T083000\nDTEND:20261130T090000\nEND:VEVENT\nBEGIN:VEVENT\nSUMMARY:Daily sample\nRRULE:FREQ=DAILY\nDTSTART:20261130T060000\nDTEND:20261130T061500\nEND:VEVENT\nEND:VCALENDAR\n";

/// Keep today's log. Only the subscription can add a result and force a rebuild.
fn linked_only() -> Home {
    strict(NOW);
    let mut h = started(Setup {
        id: "rust29f-grant-due",
        cli: &[ARGS],
        files: &[PLAIN],
    });
    plant(
        &h,
        &[
            ("work/tasks.yaml", TASKS),
            (
                "day/calendars.yaml",
                "calendars:\n- {kind: ics, url: 'keychain:example-link'}\n",
            ),
        ],
    );
    assert!(h.data.join("day/log-2026-11-30.md").is_file());
    edit_state(&h, |state| {
        state.insert("state".into(), "on".into());
    });
    let path = h.data.join("day/cursors.json");
    let mut cursors: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    let now = chrono::Utc::now().format("%Y-%m-%dT%H:%M:%S").to_string();
    for name in ["feed", "mail", "changes"] {
        cursors[name]["at"] = now.clone().into();
    }
    cursors["calendar"]["at"] = "2000-01-01T00:00:00".into();
    std::fs::write(path, cursors.to_string()).unwrap();
    std::fs::write(h.home.join("work.ics"), MEETINGS).unwrap();
    with_env(&mut h, "USER", "sample");
    fake_tools(
        &mut h,
        &[(
            "security",
            r#"echo called >> "$HOME/lookup"
echo "${SYNTH_URL:-file://$HOME/work.ics}""#,
        )],
    );
    h
}

#[test]
fn proxied_subscription_hands_over_before_the_keychain_or_request() {
    let mut h = linked_only();
    let proxy = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    with_env(
        &mut h,
        "HTTPS_PROXY",
        &format!("http://{}", proxy.local_addr().unwrap()),
    );
    with_env(&mut h, "NO_PROXY", "other.example.invalid");
    with_env(
        &mut h,
        "SYNTH_URL",
        "https://calendar.example.invalid/work.ics",
    );
    keep(&h);
    assert_refused_unwritten(&h, &["day", "watch", "once"], "proxied subscription");
    assert!(!h.home.join("lookup").exists());
    proxy.set_nonblocking(true).unwrap();
    assert_eq!(
        proxy.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
}

#[test]
fn local_file_subscription_forms_keep_the_meeting() {
    for prefix in ["file:", "file://", "file://localhost", "FILE:"] {
        let mut h = linked_only();
        let path = h.home.join("work.ics");
        let url = format!("{prefix}{}", path.display());
        with_env(&mut h, "SYNTH_ICS", &url);
        plant(
            &h,
            &[(
                "day/calendars.yaml",
                "calendars:\n- {kind: ics, url: 'env:SYNTH_ICS'}\n",
            )],
        );
        keep(&h);
        let got = run(&h, &["day", "watch", "once"], &Side::Native, false);
        assert_eq!(got.code, Some(0), "{prefix}: {:?}", got.events);
        assert!(
            !got.events
                .iter()
                .any(|event| event.contains("calendar.error")),
            "{prefix}: {:?}",
            got.events
        );
        let rows = std::fs::read_to_string(h.data.join("day/2026-11-30.jsonl")).unwrap();
        assert!(rows.contains("Weekly review"), "{prefix}: {rows}");
    }
}

#[test]
fn an_invalid_subscription_keeps_the_other_calendars_results() {
    let calendars =
        "calendars:\n- {kind: ics, url: 'env:SYNTH_ICS'}\n- {kind: ics, path: ~/work.ics}\n";
    for (url, class) in [
        ("invalid-url", "valueerror"),
        ("https://[", "valueerror"),
        ("unknown://example.invalid/", "urlerror"),
    ] {
        let mut h = linked_only();
        with_env(&mut h, "SYNTH_ICS", url);
        plant(&h, &[("day/calendars.yaml", calendars)]);
        keep(&h);
        let got = run(&h, &["day", "watch", "once"], &Side::Native, false);
        assert_eq!(got.code, Some(0), "{:?}", got.events);
        assert!(
            got.events
                .iter()
                .any(|row| row.contains("calendar.error") && row.contains(class)),
            "{:?}",
            got.events
        );
        let rows = std::fs::read_to_string(h.data.join("day/2026-11-30.jsonl")).unwrap();
        assert!(rows.contains("Weekly review"), "{url}: {rows}");
    }
}

#[test]
fn a_linked_calendar_alone_can_trigger_due_research() {
    for (checked, expected) in [
        ("null", "refreshed: 1 note(s)"),
        ("'2026-11-29T09:00:00+00:00'", "unchanged"),
    ] {
        let h = linked_only();
        plant_read_grant(&h, checked);
        let path = h.home.join("design.txt");
        std::fs::write(&path, "Decision: ship the sample plan\n").unwrap();
        // Normalizing a changed reference resets its last check.
        let document = path.canonicalize().unwrap();
        let projects = format!(
            "projects:\n  parser:\n    sources:\n    - {{kind: doc, ref: '{}', checked_at: {checked}, status: unchanged}}\n    tasks: []\n",
            document.display()
        );
        plant(&h, &[("work/projects.yaml", &projects)]);
        keep(&h);
        let got = run(&h, &["day", "watch", "once"], &Side::Native, false);
        assert_eq!(got.code, Some(0), "{}", got.stdout);
        // The result triggers a rebuild. It must reuse the poll’s subscription.
        assert_eq!(
            std::fs::read_to_string(h.home.join("lookup")).unwrap(),
            "called\n"
        );
        let rows = std::fs::read_to_string(h.data.join("day/2026-11-30.jsonl")).unwrap();
        assert!(rows.contains("Weekly review"));

        let saved = std::fs::read_to_string(h.data.join("work/projects.yaml")).unwrap();
        let ledger = careerbrew_setup::value::yaml_read(&saved).unwrap();
        let source = &ledger["projects"]["parser"]["sources"][0];
        assert_eq!(source["status"], expected);
        let stamp = source["checked_at"].as_str().unwrap();
        if checked == "null" {
            assert!(stamp.starts_with("2026-11-30T"), "{stamp}");
        } else {
            assert_eq!(stamp, checked.trim_matches('\''));
        }
    }
}

/// A linked feed must keep facts that a free/busy planner does not need.
#[test]
fn linked_calendars_keep_the_organizer_series_and_privacy_like_python() {
    strict(NOW);
    let mut h = started(Setup {
        id: "watch-linked",
        cli: &[ARGS],
        files: &[PLAIN],
    });
    let calendars = "calendars:\n- {kind: ics, url: 'env:SYNTH_ICS', me: [me@example.invalid]}\n- {kind: graph, token: 'env:SYNTH_GRAPH'}\n";
    plant(
        &h,
        &[
            ("work/tasks.yaml", TASKS),
            ("day/calendars.yaml", calendars),
        ],
    );
    let subscription = h.home.join("work.ics");
    std::fs::write(&subscription, MEETINGS).unwrap();
    with_env(
        &mut h,
        "SYNTH_ICS",
        &format!("file://{}", subscription.display()),
    );
    h.oracle_inputs.push(subscription);
    let http = h.home.join("http");
    let graph = http.join("graph.microsoft.com");
    std::fs::create_dir_all(&graph).unwrap();
    let reply = graph.join("v1.0_me_calendarView.json");
    let event = |id: &str, show: &str, hour: &str| {
        serde_json::json!({
            "subject": id, "id": id, "type": "exception", "isOrganizer": true,
            "sensitivity": "private", "showAs": show,
            "start": {"dateTime": format!("2026-11-30T{hour}:00:00Z")},
            "end": {"dateTime": format!("2026-11-30T{hour}:30:00Z")}
        })
    };
    let response = serde_json::json!({"value": [
        event("earlier", "busy", "05"), event("free", "free", "04"), event("later", "busy", "12")
    ]});
    std::fs::write(&reply, response.to_string()).unwrap();
    h.oracle_inputs.push(reply);
    with_env(&mut h, "CAREERBREW_HTTP_FIXTURES", http.to_str().unwrap());
    with_env(&mut h, "SYNTH_GRAPH", "synthetic");
    edit_state(&h, |state| {
        state.insert("state".into(), "on".into());
    });
    age_cursors(&h);
    same_turn(&h, "linked calendar turn");
    let results = std::fs::read_to_string(h.data.join("day/2026-11-30.jsonl")).unwrap();
    let rows: Vec<serde_json::Value> = results
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    for title in ["Weekly review", "earlier"] {
        let row = rows.iter().find(|r| r["title"] == title).unwrap();
        assert_eq!(row["led"], true, "{row}");
        assert_eq!(row["recurring"], true, "{row}");
        if title == "earlier" {
            assert_eq!(row["ref"], "outlook:earlier");
            assert_eq!(row["personal"], true);
        }
    }
    assert!(!rows
        .iter()
        .any(|r| r["title"] == "free" || r["title"] == "later"));
}

/// The calendar step adds one result for each ended meeting and logs a
/// missing file; the next turn finds nothing new.
#[test]
fn a_work_turn_with_a_local_calendar_is_like_python() {
    strict(NOW);
    let h = started(Setup {
        id: "rust29f-work-calendar",
        cli: &[ARGS],
        files: &[PLAIN],
    });
    for (path, text) in [
        (h.data.join("work/tasks.yaml"), TASKS),
        (h.data.join("day/calendars.yaml"), CALENDARS),
        (h.home.join("work.ics"), MEETINGS),
    ] {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    // On, without starting a watcher.
    edit_state(&h, |state| {
        state.insert("state".into(), "on".into());
    });
    age_cursors(&h);
    same_turn(&h, "rust29f-work-calendar");
    // The facts of each meeting: the owner organized it, and it repeats.
    let rows = std::fs::read_to_string(h.data.join("day/2026-11-30.jsonl")).unwrap();
    let weekly = rows.lines().find(|row| row.contains("Weekly review"));
    assert!(
        weekly.is_some_and(
            |row| row.contains(r#""led": true"#) && row.contains(r#""recurring": true"#)
        ),
        "{rows}"
    );
    let first = one_turn(&h, &Side::Native);
    assert!(
        first.events.iter().any(|e| e.contains("calendar.error")),
        "{:?}",
        first.events
    );
    // The loop's pid, start time and lock differ on every run.
    edit_state(&h, |state| {
        for name in ["code_stamp", "pid", "started_at"] {
            state.remove(name);
        }
    });
    std::fs::remove_file(h.data.join("day/watch.loop.lock")).unwrap();
    age_cursors(&h);
    same_turn(&h, "rust29f-work-calendar-again");
    // Replay the same ended meetings beside a team file. A roster must
    // neither lose the meeting nor start a fallback process.
    restore(&h);
    let results = h.data.join("day/2026-11-30.jsonl");
    std::fs::remove_file(&results).unwrap();
    std::fs::write(h.data.join("work/team.yaml"), "team: [{name: Sample}]\n").unwrap();
    keep(&h);
    let turn = observe(&h, &["day", "watch", "once"], &Side::Native);
    assert_eq!(turn.code, Some(0), "{turn:?}");
    assert!(std::fs::read_to_string(results)
        .unwrap()
        .contains("Weekly review"));
}

/// Calendar files and `me` values Python reads or names in a note: a folder,
/// an empty, blank, marked, non-text or broken file, a path relative to the
/// command's folder, and a `me` that is a text, a map or odd list items.
const ODD_CALENDARS: &str = "calendars:\n- kind: ics\n  path: '~'\n- kind: ics\n  path: ~/folder.ics\n- kind: ics\n  path: ~/empty.ics\n- kind: ics\n  path: ~/blank.ics\n- kind: ics\n  path: ~/mark.ics\n- kind: ics\n  path: ~/latin.ics\n- kind: ics\n  path: ~/page.ics\n- kind: ics\n  path: ~/open.ics\n- kind: ics\n  path: ~/two.ics\n- kind: ics\n  path: tests/fixtures/calendar/work.ics\n- kind: ics\n  path: tests/fixtures/calendar/gone.ics\n- kind: ics\n  path: ~/me1.ics\n  me: me@example.invalid\n- kind: ics\n  path: ~/me2.ics\n  me: {Me@Example.invalid: 1}\n- kind: ics\n  path: ~/me3.ics\n  me: [5, true, null, me@example.invalid]\n- kind: ics\n  path: ~/me4.ics\n  me: 0\n- kind: ics\n  path: ~/lines.ics\n";

#[test]
fn a_work_turn_with_odd_calendar_files_is_like_python() {
    strict(NOW);
    let h = started(Setup {
        id: "rust29f-work-calendar-odd",
        cli: &[ARGS],
        files: &[PLAIN],
    });
    std::fs::create_dir_all(h.data.join("work")).unwrap();
    std::fs::create_dir_all(h.data.join("day")).unwrap();
    std::fs::write(h.data.join("work/tasks.yaml"), TASKS).unwrap();
    std::fs::write(h.data.join("day/calendars.yaml"), ODD_CALENDARS).unwrap();
    std::fs::create_dir_all(h.home.join("folder.ics")).unwrap();
    let open = MEETINGS.replace("END:VCALENDAR\n", "");
    let marked = format!("\u{feff}{MEETINGS}");
    let twice = format!("{MEETINGS}{MEETINGS}");
    for (name, bytes) in [
        ("work.ics", MEETINGS.as_bytes()),
        ("empty.ics", b"".as_slice()),
        ("blank.ics", b"\n\n".as_slice()),
        ("mark.ics", marked.as_bytes()),
        (
            "latin.ics",
            b"BEGIN:VCALENDAR\nX:caf\xe9\nEND:VCALENDAR\n".as_slice(),
        ),
        ("page.ics", b"<html></html>\n".as_slice()),
        ("open.ics", open.as_bytes()),
        ("two.ics", twice.as_bytes()),
    ] {
        std::fs::write(h.home.join(name), bytes).unwrap();
    }
    // Each `me` shape reads its own meetings, so one cannot hide another.
    for n in 1..=4 {
        let own = MEETINGS.replace("UID:u", &format!("UID:me{n}-u"));
        std::fs::write(h.home.join(format!("me{n}.ics")), own).unwrap();
    }
    // A lone CR, a fold across a blank line and odd BEGIN and END lines.
    let lines = MEETINGS
        .replace("UID:u", "UID:lines-u")
        .replace("BEGIN:VEVENT", "BEGIN;X-P=1:VEVENT")
        .replace("END:VEVENT", "END :VEVENT")
        .replace("Sample sync", "Sample\rsync")
        .replace("Weekly review", "Weekly \n\n review");
    std::fs::write(h.home.join("lines.ics"), lines).unwrap();
    edit_state(&h, |state| {
        state.insert("state".into(), "on".into());
    });
    age_cursors(&h);
    same_turn(&h, "rust29f-work-calendar-odd");
    let turn = one_turn(&h, &Side::Native);
    for error in [
        "isadirectoryerror",
        "valueerror",
        "unicodedecodeerror",
        "filenotfounderror",
    ] {
        assert!(
            turn.events.iter().any(|e| e.contains(error)),
            "{error}: {:?}",
            turn.events
        );
    }
}

/// A start turns the watcher on, and its turn serves an active job search.
#[test]
fn a_work_turn_with_an_active_job_search_is_like_python() {
    strict(NOW);
    let h = started(Setup {
        id: "rust29f-work-search",
        cli: &[
            &["init"],
            ARGS,
            &["jobs", "search-start", "--date", "2026-11-02"],
        ],
        files: &[PLAIN],
    });
    let tasks = h.data.join("work/tasks.yaml");
    std::fs::create_dir_all(tasks.parent().unwrap()).unwrap();
    std::fs::write(tasks, TASKS).unwrap();
    edit_state(&h, |state| {
        state.insert("state".into(), "on".into());
    });
    age_cursors(&h);
    same_turn(&h, "job search");
}

/// A turn reads no PM email, own `/work` step, transcript source or
/// `run_pages`, so a home that saved them stays native.
#[test]
fn a_work_turn_with_daily_settings_is_like_python() {
    strict(NOW);
    let h = started(Setup {
        id: "rust29f-work-settings",
        cli: &[
            &["init"],
            &["config", "set", "pm_send_via", "email"],
            &["config", "set", "pm_email", "pm@example.invalid"],
            &["config", "set", "work_steps", "/sample-step"],
            &["config", "set", "feed_tool_sources", "mcp__chat__*=chat"],
            ARGS,
            &["config", "set", "run_pages", "false"],
        ],
        files: &[PLAIN],
    });
    let tasks = h.data.join("work/tasks.yaml");
    std::fs::create_dir_all(tasks.parent().unwrap()).unwrap();
    std::fs::write(tasks, TASKS).unwrap();
    edit_state(&h, |state| {
        state.insert("state".into(), "on".into());
    });
    age_cursors(&h);
    same_turn(&h, "daily settings");
}

const GH_SOURCE: &str = "sources:\n- kind: gh\n  author: synthetic\n";

/// The permission comes from the lock, never from a user's source row.
#[test]
fn a_granted_command_runs_once_in_a_home_without_tasks() {
    strict(NOW);
    let h = started(Setup {
        id: "rust29f-source-command",
        cli: &[],
        files: &[PLAIN],
    });
    plant(&h,&[
        ("plugins.lock.json",r#"{"plugins":{"demo":{"name":"demo","origin":"plugin:demo","exec_allowed":true,"tree_sha256":"0"}}}"#),
        ("plugins/demo/careerbrew-plugin.yaml","name: demo\nversion: '1'\nprovides:\n  evidence_sources: evidence.yaml\n"),
        ("plugins/demo/evidence.yaml","sources:\n- kind: command\n  run: /bin/sh collect.sh\n"),
        ("plugins/demo/collect.sh","echo called >> calls\necho '{\"id\":\"sample\",\"title\":\"Review\",\"at\":\"2026-11-30T08:00:00Z\"}'\n"),
    ]);
    keep(&h);
    for args in [ARGS, &["day", "watch", "once"]] {
        let got = run(&h, args, &Side::Native, false);
        assert_eq!(got.code, Some(0), "{args:?}");
        assert_eq!(
            std::fs::read_to_string(h.data.join("plugins/demo/calls")).unwrap(),
            "called\n"
        );
        assert!(std::fs::read_to_string(h.data.join("work/evidence.jsonl"))
            .unwrap()
            .contains("Review"));
    }
}

/// A `gh search prs` that prints one pull request.
fn pr(draft: bool, state: &str) -> String {
    format!(
        r#"echo '[{{"number":41,"title":"Build sample dashboard","url":"https://github.com/example/shop/pull/41","createdAt":"2026-11-30T08:00:00Z","isDraft":{draft},"state":"{state}","repository":{{"nameWithOwner":"example/shop"}}}}]'"#
    )
}

/// A `gh` source gives one result for a pull request, and a turn replaces it
/// when the draft or merge state changes. A failing `gh` is counted.
#[test]
fn a_work_turn_follows_a_pull_request_from_gh_like_python() {
    strict(NOW);
    let mut h = started(Setup {
        id: "rust29f-work-gh",
        cli: &[ARGS],
        files: &[PLAIN],
    });
    plant(
        &h,
        &[("work/tasks.yaml", TASKS), ("work/sources.yaml", GH_SOURCE)],
    );
    edit_state(&h, |state| {
        state.insert("state".into(), "on".into());
    });
    for (step, gh, fact) in [
        ("draft", pr(true, "open"), Some(r#""draft": true"#)),
        ("open", pr(false, "open"), Some(r#""draft": false"#)),
        ("merged", pr(false, "merged"), Some(r#""state": "merged""#)),
        ("failing", "exit 4".to_owned(), None),
        ("not-json", "echo 'sample text'".to_owned(), None),
    ] {
        fake_tools(&mut h, &[("gh", &gh)]);
        age_cursors(&h);
        same_turn(&h, &format!("rust29f-work-gh-{step}"));
        let first = one_turn(&h, &Side::Native);
        match fact {
            Some(fact) => {
                let rows = std::fs::read_to_string(h.data.join("day/2026-11-30.jsonl")).unwrap();
                assert!(rows.contains(fact), "{step}: {rows}");
                assert_eq!(rows.matches("pr:example/shop#41").count(), 1, "{rows}");
            }
            None => assert!(
                first
                    .events
                    .iter()
                    .any(|e| e.contains("work.collect.error")),
                "{step}: {:?}",
                first.events
            ),
        }
        // The loop's pid, start time and lock differ on every run.
        edit_state(&h, |state| {
            for name in ["code_stamp", "pid", "started_at"] {
                state.remove(name);
            }
        });
        std::fs::remove_file(h.data.join("day/watch.loop.lock")).unwrap();
    }
}

const ASK: &str = r#"{"actor": "other", "actor_id": "", "at": "2026-11-30T08:30:00Z", "channel": "", "evidence": false, "evidence_rule": "", "from": "", "id": "acme:1", "importance": "", "kind": "dm", "links": [], "origin": "user", "personal": false, "personal_by": "", "project": "", "rule": "asked-me", "signal": "", "source": "acme", "status": "", "tags": [], "team": [], "thread": "", "title": "Sample ask", "to_me": true, "triage": "act", "url": ""}
"#;

/// A notice an older careerbrew saved, without the later fields.
const OLD_NOTICE: &str = r#"{"items": [{"acted_at": "", "at": "2026-11-29T13:00:00Z", "count": 1, "created_at": "2026-11-29T10:00:00-05:00", "headline": "Old sample", "id": "n-old", "item": "", "key": "feed:old", "kind": "dm", "next": "reply in acme", "popup": "off", "priority": 4, "priority_why": "4 for a direct message", "refs": ["old"], "resolved": "", "snooze_until": "", "source": "acme", "status": "dismissed", "sub": "dm", "updated_at": "2026-11-29T10:00:00-05:00", "why": "it was sent to you directly"}], "popups": []}"#;

/// With pop-ups on, a turn adds the notice of a new ask and keeps the older
/// one; a turn with nothing new does not write the file again.
#[test]
fn a_work_turn_with_notifications_on_is_like_python() {
    strict(NOW);
    let h = started(Setup {
        id: "rust29f-work-notify",
        cli: &[ARGS],
        files: &[PLAIN],
    });
    plant(
        &h,
        &[
            ("work/tasks.yaml", TASKS),
            ("work/feed/events.jsonl", ASK),
            ("day/notifications.json", OLD_NOTICE),
        ],
    );
    let settings = h.data.join("settings.yaml");
    let kept = std::fs::read_to_string(&settings).unwrap_or_default();
    std::fs::write(&settings, kept + "notify_events: true\n").unwrap();
    edit_state(&h, |state| {
        state.insert("state".into(), "on".into());
    });
    age_cursors(&h);
    same_turn(&h, "rust29f-work-notify");
    let first = one_turn(&h, &Side::Native);
    assert!(
        first.events.iter().any(|e| e.contains("notify.check")),
        "{:?}",
        first.events
    );
    let notices = h.data.join("day/notifications.json");
    let saved = std::fs::read_to_string(&notices).unwrap();
    assert!(
        saved.contains("Old sample") && saved.contains("feed:acme:1"),
        "{saved}"
    );
    let written = std::fs::metadata(&notices).unwrap().modified().unwrap();
    // The loop's pid, start time and lock differ on every run.
    edit_state(&h, |state| {
        for name in ["code_stamp", "pid", "started_at"] {
            state.remove(name);
        }
    });
    std::fs::remove_file(h.data.join("day/watch.loop.lock")).unwrap();
    age_cursors(&h);
    same_turn(&h, "rust29f-work-notify-again");
    assert_eq!(
        std::fs::metadata(&notices).unwrap().modified().unwrap(),
        written,
        "a turn with nothing new wrote the notices"
    );
}

/// A plugin command's evidence row may have no `title`, no `at`, or
/// neither; a turn keeps such a home native.
#[test]
fn a_work_turn_with_bare_evidence_rows_is_like_python() {
    strict(NOW);
    let h = started(Setup {
        id: "rust29f-work-bare-rows",
        cli: &[ARGS],
        files: &[PLAIN],
    });
    plant(
        &h,
        &[
            ("work/tasks.yaml", TASKS),
            ("work/evidence.jsonl", BARE_ROWS),
        ],
    );
    edit_state(&h, |state| {
        state.insert("state".into(), "on".into());
    });
    age_cursors(&h);
    same_turn(&h, "bare evidence rows");
}

const BARE_ROWS: &str = r#"{"id": "p:no-title", "at": "2026-11-30T08:00:00Z", "kind": "external", "origin": "plugin:p", "tags": ["ownership"]}
{"id": "p:no-time", "title": "Sample", "origin": "plugin:p"}
{"id": "p:id-only"}
"#;

/// A turn reads each saved time of the last good mail check as Python does: a
/// time it cannot read fails the mail source and stays.
#[test]
fn a_work_turn_with_an_odd_mail_check_time_is_like_python() {
    strict(NOW);
    let h = started(Setup {
        id: "rust29f-work-mail-time",
        cli: &[ARGS],
        files: &[PLAIN],
    });
    plant(&h, &[("work/tasks.yaml", TASKS)]);
    edit_state(&h, |state| {
        state.insert("state".into(), "on".into());
    });
    for (step, last_good) in [
        ("date", Canon::Str("2026-11-29".into())),
        ("word", Canon::Str("yesterday".into())),
        ("offset", Canon::Str("2026-11-29T09:00:00Z".into())),
        ("number", Canon::Int(5.into())),
        ("true", Canon::Bool(true)),
        ("list", Canon::List(vec![Canon::Int(1.into())])),
        (
            "map",
            Canon::Map(vec![(Canon::Str("a".into()), Canon::Int(1.into()))]),
        ),
        // No saved time: the time of the last check that did not fail.
        ("fallback", Canon::Null),
    ] {
        age_cursors(&h);
        edit_mail_cursor(&h, last_good);
        same_turn(&h, &format!("rust29f-work-mail-time-{step}"));
        // The loop's pid, start time and lock differ on every run.
        edit_state(&h, |state| {
            for name in ["code_stamp", "pid", "started_at"] {
                state.remove(name);
            }
        });
        std::fs::remove_file(h.data.join("day/watch.loop.lock")).unwrap();
    }
}

/// Set `last_good` of the mail cursor, sealed or not.
fn edit_mail_cursor(h: &Home, last_good: Canon) {
    use careerbrew_vault::canon::insert;
    let keys = |create| {
        careerbrew_vault::synthetic::key_for_data(&h.data, std::path::Path::new(&h.key), create)
    };
    let store =
        careerbrew_vault::store::Store::new(&h.data, !h.data.join(".plaintext").exists(), &keys);
    let path = h.data.join("day/cursors.json");
    let mut value = store.read_json(&path, Canon::Null, false).unwrap();
    let Canon::Map(cursors) = &mut value else {
        panic!("missing cursors")
    };
    let mail = cursors
        .iter_mut()
        .find(|(name, _)| *name == Canon::Str("mail".into()));
    let Some((_, Canon::Map(fields))) = mail else {
        panic!("no mail cursor")
    };
    insert(fields, Canon::Str("last_good".into()), last_good);
    store.write_json(&path, &value).unwrap();
    // Each side of a turn starts from the kept home.
    keep(h);
}

/// A `/work` step as a mapping, the two `jobs_*` lists and an unanswered
/// telemetry question leave a turn writing what Python writes.
#[test]
fn a_work_turn_with_list_settings_is_like_python() {
    strict(NOW);
    let h = started(Setup {
        id: "rust29f-work-lists",
        cli: &[ARGS],
        files: &[PLAIN],
    });
    plant(&h, &[("work/tasks.yaml", TASKS)]);
    let settings = h.data.join("settings.yaml");
    let kept = std::fs::read_to_string(&settings).unwrap_or_default();
    std::fs::write(&settings, kept + LISTS).unwrap();
    edit_state(&h, |state| {
        state.insert("state".into(), "on".into());
    });
    age_cursors(&h);
    same_turn(&h, "list settings");
}

const LISTS: &str = "jobs_weakest_first:\n- coding\njobs_last_funnel:\n- 4\n- 2\n- 1\n- 0\nwork_steps:\n- sample-step\n- name: other-step\n  run: 'true'\ntelemetry_consent: unset\n";

const RECEIPT: &str = r#"/bin/mkdir -p "$CAREER_OPS_ROOT"
echo "$*" >>"$CAREER_OPS_ROOT/asked"
echo 'scanning'
echo '{"version":"careerops.scan.receipt@1","scanned":3,"found":5,"filtered":2,"duplicates":1,"added":2,"errors":[],"failed_boards":["x"]}'"#;

/// `day watch once` in a home with no work rebuilds beside signal resets.
#[test]
fn watch_once_reads_signal_resets_like_python() {
    strict(NOW);
    let id = "rust29f-once-resets";
    let h = started(Setup {
        id,
        cli: &[ARGS],
        files: &[PLAIN],
    });
    plant(
        &h,
        &[(
            "day/signal-resets.json",
            r#"{"resets": {"goal|careerbrew": "2026-11-20T10:00:00-05:00"}}"#,
        )],
    );
    let _ = std::fs::remove_file(h.data.join("day/log-2026-11-30.md"));
    age_cursors(&h);
    same(&h, &["day", "watch", "once"], false, id);
}

/// A watcher turn with the daily job scan on runs the scan once a day and
/// records its counts, or why it has none.
#[test]
fn a_work_turn_runs_the_daily_scan_like_python() {
    strict(NOW);
    for (id, npm, installed) in [
        ("rust29f-scan-ok", RECEIPT, true),
        ("rust29f-scan-silent", "echo nope; exit 3", true),
        ("rust29f-scan-missing", RECEIPT, false),
    ] {
        let mut h = started(Setup {
            id,
            cli: &[ARGS],
            files: &[PLAIN],
        });
        fake_tools(&mut h, &[("npm", npm)]);
        let checkout = h.home.join("career-ops");
        std::fs::create_dir_all(&checkout).unwrap();
        if installed {
            std::fs::write(checkout.join("package.json"), "{}\n").unwrap();
        }
        with_env(
            &mut h,
            "CAREERBREW_CAREER_OPS_DIR",
            checkout.to_str().unwrap(),
        );
        std::fs::create_dir_all(h.data.join("work")).unwrap();
        std::fs::write(h.data.join("work/tasks.yaml"), TASKS).unwrap();
        let settings = h.data.join("settings.yaml");
        let mut text = std::fs::read_to_string(&settings).unwrap_or_default();
        text.push_str("jobs_scan_daily: true\n");
        std::fs::write(settings, text).unwrap();
        edit_state(&h, |state| {
            state.insert("state".into(), "on".into());
        });
        age_cursors(&h);
        same_turn(&h, id);
        let first = one_turn(&h, &Side::Native);
        assert!(
            first.events.iter().any(|e| e.contains("jobs.scan.daily")),
            "{id}: {:?}",
            first.events
        );
        // The second turn of the day has its run already.
        edit_state(&h, |state| {
            for name in ["code_stamp", "pid", "started_at"] {
                state.remove(name);
            }
        });
        std::fs::remove_file(h.data.join("day/watch.loop.lock")).unwrap();
        age_cursors(&h);
        same_turn(&h, &format!("{id}-again"));
    }
}

const EVIDENCE: &str = "{\"at\": \"2026-11-27T08:20:00-05:00\", \"id\": \"note:kept\", \"kind\": \"note\", \"origin\": \"user\", \"tags\": [\"delivery\"], \"title\": \"Shipped a sample change\"}\n";
const EVENTS: &str = "{\"at\": \"2026-11-30T08:00:00Z\", \"evidence\": false, \"id\": \"e1\", \"kind\": \"review\", \"origin\": \"user\", \"source\": \"github\", \"title\": \"Sample review ask\", \"to_me\": true, \"triage\": \"act\", \"url\": \"https://example.invalid/pr/1\"}\n";
const NOTIFICATIONS: &str = "{\"items\": [{\"id\": \"n-1\", \"key\": \"feed:e1\", \"kind\": \"ask\", \"source\": \"chat\", \"headline\": \"Synthetic ask\", \"why\": \"sample\", \"next\": \"Reply\", \"status\": \"new\", \"priority\": 3, \"count\": 1}]}\n";

/// The records a home in daily use keeps beside its tasks.
const KEPT: &[(&str, &str)] = &[
    ("work/evidence.jsonl", EVIDENCE),
    ("work/feed/events.jsonl", EVENTS),
    (
        "work/feed-rules.yaml",
        "rules:\n- name: mine\n  when: {kind: review}\n  triage: fyi\n",
    ),
    ("work/connectors.yaml", "connectors: []\n"),
    ("day/notifications.json", NOTIFICATIONS),
];

fn plant(h: &Home, files: &[(&str, &str)]) {
    for (rel, text) in files {
        let path = h.data.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
}

/// A company plugin that sets team work hours and nothing else.
fn team_hours(start: &str, end: &str) -> [(&'static str, String); 3] {
    [
        (
            "plugins.lock.json",
            r#"{"plugins":{"demo":{"name":"demo","version":"1","origin":"plugin:demo"}}}"#.into(),
        ),
        (
            "plugins/demo/careerbrew-plugin.yaml",
            format!("name: demo\nversion: '1'\nteam_settings: teams.yaml\nsettings_defaults:\n  work_start: '{start}'\n  work_end: '{end}'\n"),
        ),
        ("plugins/demo/teams.yaml", "example: {}\n".into()),
    ]
}

fn plant_team_hours(h: &Home, start: &str, end: &str) {
    for (rel, text) in team_hours(start, end) {
        plant(h, &[(rel, &text)]);
    }
}

/// A plugin's team work hours shape the plan a work turn rebuilds.
#[test]
fn a_turn_beside_team_work_hours_like_python() {
    strict(NOW);
    let h = started(Setup {
        id: "rust29f-team-hours",
        cli: &[ARGS],
        files: &[PLAIN],
    });
    plant(&h, &[("work/tasks.yaml", TASKS)]);
    plant_team_hours(&h, "09:00", "15:00");
    edit_state(&h, |state| {
        state.insert("state".into(), "on".into());
    });
    let _ = std::fs::remove_file(h.data.join("day/log-2026-11-30.md"));
    let _ = std::fs::remove_file(h.data.join("day/plan-2026-11-30.json"));
    age_cursors(&h);
    same_turn(&h, "rust29f-team-hours");
}

/// The saved team overrides the manifest's work start. A watcher that
/// ignores the selection schedules the first task at 09:00 instead.
#[test]
fn selected_team_sets_the_first_work_block_like_python() {
    strict(NOW);
    let h = started(Setup {
        id: "rust29f-selected-team",
        cli: &[ARGS],
        files: &[PLAIN],
    });
    plant_team_hours(&h, "09:00", "17:00");
    plant(
        &h,
        &[
            ("work/tasks.yaml", TASKS),
            (
                "plugins/demo/teams.yaml",
                "example:\n  work_start: '10:30'\n  target_level: staff\n  pm_report_title: Team update\n  future_team: [a, b]\n",
            ),
            ("plugins/demo/evidence.yaml", "sources: []\n"),
            ("plugins/demo/commands/sync.md", "List the current tasks.\n"),
            ("plugins/demo/team.yaml", "team: []\n"),
            ("plugins/demo/careerbrew-plugin.yaml", r#"name: demo
version: '1'
team_settings: teams.yaml
settings_defaults:
  work_start: '09:00'
  work_end: '17:00'
  ladder: generic-swe
  standup_minutes: 15
  future_default: {nested: true}
provides:
  evidence_sources: evidence.yaml
  commands: commands/
connector_defaults:
  jira: {base_url: https://jira.example.com}
live: {team: team.yaml}
policy:
  agent_may_read_business: false
  allowed_routes: [local]
"#,
            ),
            ("settings.yaml", "selected_team: example\n"),
        ],
    );
    edit_state(&h, |state| {
        state.insert("state".into(), "on".into());
    });
    for rel in ["day/log-2026-11-30.md", "day/plan-2026-11-30.json"] {
        let _ = std::fs::remove_file(h.data.join(rel));
    }
    age_cursors(&h);
    let files = [
        "plugins/demo/teams.yaml",
        "plugins/demo/careerbrew-plugin.yaml",
    ];
    let read = || files.map(|path| std::fs::read(h.data.join(path)).unwrap());
    let before = read();
    same_turn(&h, "rust29f-selected-team");
    assert_eq!(read(), before);
    let saved = std::fs::read(h.data.join("day/plan-2026-11-30.json")).unwrap();
    let plan: serde_json::Value = serde_json::from_slice(&saved).unwrap();
    assert_eq!(plan["schedule"][0]["start"], "2026-11-30T10:30+00:00");
}

/// A company plugin that lets an agent read business data, and one project
/// source last checked at `checked`.
fn plant_read_grant(h: &Home, checked: &str) {
    let lock = r#"{"plugins":{"demo":{"name":"demo","version":"1","origin":"plugin:demo"}}}"#;
    let manifest = "name: demo\nversion: '1'\npolicy:\n  agent_may_read_business: true\n";
    let projects = format!(
        "projects:\n  parser:\n    sources:\n    - {{kind: tracker, ref: PAR-1, checked_at: {checked}, status: ''}}\n    tasks: []\n"
    );
    plant(
        h,
        &[
            ("plugins.lock.json", lock),
            ("plugins/demo/careerbrew-plugin.yaml", manifest),
            ("work/projects.yaml", &projects),
        ],
    );
}

/// The grant changes nothing while no source is due: the rebuild matches.
#[test]
fn a_rebuild_beside_the_read_grant_like_python() {
    strict(NOW);
    let h = started(Setup {
        id: "rust29f-grant",
        cli: &[ARGS],
        files: &[PLAIN],
    });
    plant_read_grant(&h, "'2026-11-29T09:00:00+00:00'");
    edit_state(&h, |state| {
        state.insert("state".into(), "on".into());
    });
    let _ = std::fs::remove_file(h.data.join("day/log-2026-11-30.md"));
    age_cursors(&h);
    same_turn(&h, "rust29f-grant");
}

/// A source that is stale and was checked today is not read again, so the
/// rebuild matches.
#[test]
fn a_rebuild_beside_a_stale_source_checked_today_like_python() {
    strict(NOW);
    let h = started(Setup {
        id: "rust29f-grant-today",
        cli: &[ARGS],
        files: &[PLAIN],
    });
    plant_read_grant(&h, "'2026-11-30T00:00:01+00:00'");
    plant(
        &h,
        &[(
            "work/projects.yaml",
            "projects:\n  parser:\n    stale_after_days: 0\n    sources:\n    - {kind: tracker, ref: PAR-1, checked_at: '2026-11-30T00:00:01+00:00', status: ''}\n    tasks: []\n",
        )],
    );
    edit_state(&h, |state| {
        state.insert("state".into(), "on".into());
    });
    let _ = std::fs::remove_file(h.data.join("day/log-2026-11-30.md"));
    age_cursors(&h);
    same_turn(&h, "rust29f-grant-today");
}

const ONE_CALENDAR: &str = "calendars:\n- kind: ics\n  path: ~/work.ics\n";
const ONE_MEETING: &str = "BEGIN:VCALENDAR\nVERSION:2.0\nBEGIN:VEVENT\nUID:u1\nSUMMARY:Sample sync\nDTSTART:20261130T070000\nDTEND:20261130T073000\nEND:VEVENT\nEND:VCALENDAR\n";

/// Saved meetings with nothing new rebuild nothing, so a due source stays
/// unread on both sides.
#[test]
fn saved_meetings_beside_a_due_source_and_the_grant_like_python() {
    strict(NOW);
    let h = started(Setup {
        id: "rust29f-grant-meeting",
        cli: &[ARGS],
        files: &[PLAIN],
    });
    plant(
        &h,
        &[
            ("work/tasks.yaml", TASKS),
            ("day/calendars.yaml", ONE_CALENDAR),
        ],
    );
    std::fs::write(h.home.join("work.ics"), ONE_MEETING).unwrap();
    edit_state(&h, |state| {
        state.insert("state".into(), "on".into());
    });
    age_cursors(&h);
    keep(&h);
    let first = one_turn(&h, &Side::Native);
    assert_eq!(first.code, Some(0), "{:?}", first.events);
    // The loop's pid, start time and lock differ on every run.
    edit_state(&h, |state| {
        for name in ["code_stamp", "pid", "started_at"] {
            state.remove(name);
        }
    });
    std::fs::remove_file(h.data.join("day/watch.loop.lock")).unwrap();
    plant_read_grant(&h, "null");
    age_cursors(&h);
    same_turn(&h, "rust29f-grant-meeting");
}

/// A team file that sets work hours and nothing else is served.
#[test]
fn a_turn_beside_team_file_hours_like_python() {
    strict(NOW);
    let h = started(Setup {
        id: "rust29f-team-file",
        cli: &[ARGS],
        files: &[PLAIN],
    });
    plant(&h, &[("work/tasks.yaml", TASKS)]);
    plant_team_hours(&h, "09:00", "17:00");
    plant(
        &h,
        &[
            (
                "plugins/demo/teams.yaml",
                "example:\n  work_start: '09:00'\n  work_end: '15:00'\n",
            ),
            ("settings.yaml", "selected_team: example\n"),
        ],
    );
    edit_state(&h, |state| {
        state.insert("state".into(), "on".into());
    });
    let _ = std::fs::remove_file(h.data.join("day/log-2026-11-30.md"));
    let _ = std::fs::remove_file(h.data.join("day/plan-2026-11-30.json"));
    age_cursors(&h);
    same_turn(&h, "rust29f-team-file");
}

#[test]
fn a_rebuild_reads_due_sources_and_ignores_unselected_team_keys() {
    strict(NOW);
    let args = &["day", "watch", "once"];
    let home = || {
        let h = started(Setup {
            id: "rust29f-grant-due",
            cli: &[ARGS],
            files: &[PLAIN],
        });
        let _ = std::fs::remove_file(h.data.join("day/log-2026-11-30.md"));
        h
    };
    let due = home();
    plant_read_grant(&due, "null");
    keep(&due);
    assert_eq!(run(&due, args, &Side::Native, false).code, Some(0));

    let team = home();
    plant_team_hours(&team, "09:00", "15:00");
    let teams = "plugins/demo/teams.yaml";
    plant(&team, &[(teams, "example:\n  target_level: staff\n")]);
    keep(&team);
    assert_eq!(run(&team, args, &Side::Native, false).code, Some(0));
    restore(&team);
    plant(&team, &[(teams, "example:\n  future_setting: 1\n")]);
    keep(&team);
    assert_eq!(run(&team, args, &Side::Native, false).code, Some(0));
}

/// Without an interval the loop turns only in work hours. 07:00 is inside the
/// team's hours and outside the default ones, so only the team's hours let
/// this loop turn.
#[test]
fn a_loop_turns_in_team_work_hours_without_python() {
    strict(NOW);
    let h = started(Setup {
        id: "rust29f-team-window",
        cli: &[ARGS],
        files: &[PLAIN],
    });
    plant_team_hours(&h, "06:00", "15:00");
    edit_state(&h, |state| {
        state.insert("state".into(), "on".into());
    });
    age_cursors(&h);
    let mut cmd = std::process::Command::new(BIN);
    cmd.args(["__day-watch", "--turns=1"]);
    base(&mut cmd, &h);
    cmd.env("CAREERBREW_NOW", "2026-11-30T07:00:00")
        .env("CAREERBREW_NATIVE_PYTHON", "/nonexistent/python");
    let mut child = cmd.spawn().unwrap();
    let ends = std::time::Instant::now() + std::time::Duration::from_secs(60);
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break Some(status);
        }
        if std::time::Instant::now() > ends {
            child.kill().unwrap();
            child.wait().unwrap();
            break None;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    };
    assert_eq!(
        status.and_then(|s| s.code()),
        Some(0),
        "the loop made no turn"
    );
}

/// Weekly numbers over an evidence log with no time: the review share is left
/// out with its `metrics.weekly.skip` row, and the file is still written.
#[test]
fn weekly_numbers_over_untimed_evidence_like_python() {
    strict(NOW);
    let mut h = started(Setup {
        id: "rust29f-weekly-untimed",
        cli: &[ARGS],
        files: &[PLAIN],
    });
    let out = h.home.join("weekly");
    with_env(&mut h, "CAREERBREW_METRICS_DIR", out.to_str().unwrap());
    plant(
        &h,
        &[
            ("work/tasks.yaml", TASKS),
            (
                "metrics-share.json",
                "{\"machine_id\": \"0123456789abcdef\"}",
            ),
            (
                "work/evidence.jsonl",
                "{\"id\": \"e1\", \"kind\": \"review\", \"origin\": \"user\", \"source\": \"github\", \"title\": \"Resolved a sample incident\"}\n",
            ),
        ],
    );
    let settings = h.data.join("settings.yaml");
    let mut text = std::fs::read_to_string(&settings).unwrap_or_default();
    text.push_str("metrics_share: true\n");
    std::fs::write(settings, text).unwrap();
    let _ = std::fs::remove_file(h.data.join("day/log-2026-11-30.md"));
    edit_state(&h, |state| {
        state.insert("state".into(), "on".into());
    });
    age_cursors(&h);
    same_turn(&h, "rust29f-weekly-untimed");
    let turn = one_turn(&h, &Side::Native);
    assert!(
        turn.events
            .iter()
            .any(|e| e.contains("metrics.weekly.skip")),
        "{:?}",
        turn.events
    );
}

/// Python reads an empty time as no time, alone and beside a time.
#[test]
fn a_work_turn_reads_empty_evidence_times_like_python() {
    strict(NOW);
    for (id, evidence, skips) in [
        ("rust29f-empty-times", EMPTY_TIMES.to_owned(), true),
        (
            "rust29f-empty-and-timed",
            format!("{EMPTY_TIMES}{TIMED}"),
            false,
        ),
    ] {
        let mut h = started(Setup {
            id,
            cli: &[ARGS],
            files: &[PLAIN],
        });
        let out = weekly_due(
            &mut h,
            "{\"machine_id\": \"0123456789abcdef\"}",
            &[("work/evidence.jsonl", &evidence)],
        );
        same_turn(&h, id);
        let turn = one_turn(&h, &Side::Native);
        let skipped = turn
            .events
            .iter()
            .any(|e| e.contains("metrics.weekly.skip"));
        assert_eq!(skipped, skips, "{id}: {:?}", turn.events);
        assert!(out.join("weekly-2026-W49.json").is_file(), "{id}");
    }
}

/// Local times belong to their local day. Only matching evidence reaches
/// the subtraction in promo.assess, but all timed rows reach weekly review.
#[test]
fn a_work_turn_reads_local_evidence_like_python() {
    strict(NOW);
    for (id, tags, other) in [
        ("local-evidence", "[]", ""),
        ("local-evidence-mixed", "[]", TIMED),
        ("local-evidence-promo", r#"["delivery"]"#, ""),
    ] {
        let evidence = format!(
            r#"{{"at": "2026-11-30T00:15:00", "id": "e1", "kind": "note", "origin": "user", "source": "manual", "tags": {tags}, "title": "Sample result"}}
{other}"#
        );
        let mut h = started(Setup {
            id,
            cli: &[ARGS],
            files: &[PLAIN],
        });
        let out = weekly_due(
            &mut h,
            "{\"machine_id\": \"0123456789abcdef\"}",
            &[("work/evidence.jsonl", &evidence)],
        );
        same_turn(&h, id);
        assert!(out.join("weekly-2026-W49.json").is_file(), "{id}");
    }
}

const EMPTY_TIMES: &str = r#"{"at": "", "id": "e1", "kind": "review", "origin": "user", "source": "github", "title": "Resolved a sample incident"}
{"at": "", "id": "e2", "kind": "review", "origin": "user", "source": "github", "title": "Reviewed a sample change"}
"#;
const TIMED: &str = r#"{"at": "2026-11-30T08:20:00Z", "id": "e3", "kind": "review", "origin": "user", "source": "github", "title": "Shipped a sample fix"}
"#;

/// A null time stops the turn before the inbox, log or weekly report runs.
#[test]
fn a_work_turn_over_a_null_evidence_time_stops_unwritten() {
    strict(NOW);
    let mut h = started(Setup {
        id: "rust29f-null-time",
        cli: &[ARGS],
        files: &[PLAIN],
    });
    weekly_due(
        &mut h,
        "{\"machine_id\": \"0123456789abcdef\"}",
        &[("work/evidence.jsonl", NULL_TIME)],
    );
    assert_ended_unwritten(&h, &["day", "watch", "once"], 1, "a null time");
}

const NULL_TIME: &str = r#"{"at": null, "id": "e1", "kind": "review", "origin": "user", "source": "github", "title": "A sample entry"}
"#;

/// The preflight reads the weekly numbers without starting career-ops'
/// `calibrate.mjs`: one start in a turn that writes, none before a hand-over.
#[test]
fn a_work_turn_starts_calibrate_once_and_never_before_a_hand_over() {
    strict(NOW);
    let args = &["day", "watch", "once"];
    for (id, machine, printed, starts) in [
        (
            "rust29f-calibrate-once",
            "{\"machine_id\": \"0123456789abcdef\"}",
            "{}",
            1,
        ),
        // Broken JSON is no calibration data, and the report is written.
        (
            "rust29f-calibrate-broken",
            "{\"machine_id\": \"0123456789abcdef\"}",
            "{broken",
            1,
        ),
        // Bands that are no list hold no rated band.
        (
            "rust29f-calibrate-object-bands",
            "{\"machine_id\": \"0123456789abcdef\"}",
            "{\"verdict\":{\"kind\":\"flat\"},\"bands\":{\"low\":1}}",
            1,
        ),
        // The machine id is read after the review: Python's to answer.
        ("rust29f-calibrate-refused", "[1]", "{}", 0),
    ] {
        let mut h = started(Setup {
            id,
            cli: &[ARGS],
            files: &[PLAIN],
        });
        fake_tools(
            &mut h,
            &[(
                "node",
                &format!("echo start >> \"$HOME/node-starts\"; echo '{printed}'"),
            )],
        );
        let code = h.home.join("career-ops-code");
        std::fs::create_dir_all(&code).unwrap();
        std::fs::write(code.join("calibrate.mjs"), "").unwrap();
        with_env(&mut h, "CAREERBREW_CAREER_OPS_DIR", code.to_str().unwrap());
        std::fs::create_dir_all(h.data.join("career-ops")).unwrap();
        let out = weekly_due(&mut h, machine, &[]);
        if starts == 1 {
            let done = observe(&h, args, &Side::Native);
            assert_eq!(done.code, Some(0), "{id}: {done:?}");
            assert!(out.join("weekly-2026-W49.json").is_file(), "{id}: {done:?}");
        } else {
            assert_refused_unwritten(&h, args, id);
        }
        let seen = std::fs::read_to_string(h.home.join("node-starts")).unwrap_or_default();
        assert_eq!(seen.lines().count(), starts, "{id}");
    }
}

/// A work turn that owes the week's numbers; the folder they go to.
fn weekly_due(h: &mut Home, machine: &str, kept: &[(&str, &str)]) -> std::path::PathBuf {
    let out = h.home.join("weekly");
    with_env(h, "CAREERBREW_METRICS_DIR", out.to_str().unwrap());
    plant(
        h,
        &[("work/tasks.yaml", TASKS), ("metrics-share.json", machine)],
    );
    // Before `age_cursors`, which saves the home that each turn restores.
    plant(h, kept);
    let settings = h.data.join("settings.yaml");
    let mut text = std::fs::read_to_string(&settings).unwrap_or_default();
    text.push_str("metrics_share: true\n");
    std::fs::write(settings, text).unwrap();
    let _ = std::fs::remove_file(h.data.join("day/log-2026-11-30.md"));
    edit_state(h, |state| {
        state.insert("state".into(), "on".into());
    });
    age_cursors(h);
    out
}

/// A marked event whose evidence row is kept in the form Python writes, and
/// an event the agent reviewed.
const MARKED: &[(&str, &str)] = &[
    (
        "work/evidence.jsonl",
        "{\"at\": \"2026-11-27T08:20:00-05:00\", \"feed_source\": \"github\", \"id\": \"e2\", \"kind\": \"feed\", \"origin\": \"user\", \"tags\": [], \"title\": \"Resolved a sample page\"}\n",
    ),
    (
        "work/feed/events.jsonl",
        "{\"agent_analysis\": {\"needs_user\": false, \"project\": \"\", \"summary\": \"Sample review\"}, \"at\": \"2026-11-27T08:20:00Z\", \"evidence\": true, \"id\": \"e2\", \"kind\": \"review\", \"origin\": \"user\", \"source\": \"github\", \"title\": \"Resolved a sample page\", \"triage\": \"fyi\"}\n",
    ),
];

/// A work turn beside kept evidence, feed events, rules and notices.
#[test]
fn a_work_turn_reads_kept_records_like_python() {
    strict(NOW);
    for (id, kept) in [
        ("rust29f-kept-all", KEPT),
        ("rust29f-kept-evidence", &KEPT[..1]),
        ("rust29f-kept-events", &KEPT[1..3]),
        ("rust29f-kept-marked", MARKED),
    ] {
        let h = started(Setup {
            id,
            cli: &[ARGS],
            files: &[PLAIN],
        });
        plant(&h, &[("work/tasks.yaml", TASKS)]);
        plant(&h, kept);
        edit_state(&h, |state| {
            state.insert("state".into(), "on".into());
        });
        age_cursors(&h);
        same_turn(&h, id);
    }
}

/// Saved notices that are no JSON fail the notify step, and the inbox step of
/// a turn that rebuilds. The other steps run.
#[test]
fn a_work_turn_with_broken_notices_is_like_python() {
    strict(NOW);
    for (id, rebuild) in [
        ("rust29f-notices-broken", false),
        ("rust29f-notices-broken-rebuild", true),
    ] {
        let h = started(Setup {
            id,
            cli: &[ARGS],
            files: &[PLAIN],
        });
        plant(
            &h,
            &[
                ("work/tasks.yaml", TASKS),
                ("day/notifications.json", "{\"items\": ["),
            ],
        );
        let settings = h.data.join("settings.yaml");
        let kept = std::fs::read_to_string(&settings).unwrap_or_default();
        std::fs::write(&settings, kept + "notify_events: true\n").unwrap();
        if rebuild {
            let _ = std::fs::remove_file(h.data.join("day/log-2026-11-30.md"));
        }
        edit_state(&h, |state| {
            state.insert("state".into(), "on".into());
            if rebuild {
                state.remove("last_inbox");
            }
        });
        age_cursors(&h);
        same_turn(&h, id);
        assert_eq!(
            std::fs::read_to_string(h.data.join("day/notifications.json")).unwrap(),
            r#"{"items": ["#
        );
        if rebuild {
            // The stored inbox is counted, so the count is saved again.
            let state = state_text(&h);
            assert!(state.contains(r#""last_inbox":"1:0""#), "{state}");
        }
    }
}

/// A work hour with one hour digit is a time, as `planner._at` reads it.
#[test]
fn a_work_turn_with_a_short_work_hour_is_like_python() {
    strict(NOW);
    let id = "rust29f-work-short-hour";
    let h = started(Setup {
        id,
        cli: &[ARGS],
        files: &[PLAIN],
    });
    plant(&h, &[("work/tasks.yaml", TASKS)]);
    let settings = h.data.join("settings.yaml");
    let kept = std::fs::read_to_string(&settings).unwrap_or_default();
    std::fs::write(&settings, kept + "work_start: '9:00'\nwork_end: '17:5'\n").unwrap();
    let _ = std::fs::remove_file(h.data.join("day/log-2026-11-30.md"));
    edit_state(&h, |state| {
        state.insert("state".into(), "on".into());
    });
    age_cursors(&h);
    same_turn(&h, id);
}

/// The turn's evidence source: a marked event of today joins the evidence,
/// an older form of a row is replaced, and today's evidence joins the
/// results, where the inbox reads it.
#[test]
fn a_work_turn_keeps_new_evidence_like_python() {
    strict(NOW);
    let event = |id: &str, title: &str| {
        format!("{{\"at\": \"2026-11-30T08:20:00Z\", \"evidence\": true, \"id\": \"{id}\", \"kind\": \"review\", \"origin\": \"user\", \"source\": \"github\", \"tags\": [\"ownership\"], \"title\": \"{title}\", \"url\": \"https://example.invalid/{id}\"}}\n")
    };
    let kept = |id: &str, kind: &str, title: &str| {
        format!("{{\"at\": \"2026-11-30T08:20:00Z\", \"id\": \"{id}\", \"kind\": \"{kind}\", \"origin\": \"user\", \"tags\": [], \"title\": \"{title}\"}}\n")
    };
    let marked = event("e1", "Resolved a sample incident");
    let old_form = kept("e2", "feed", "Old sample title");
    let replaced = event("e2", "New sample title");
    let noted = kept("note:a", "note", "Ship the parser cleanup");
    let shipped = kept("pr:example/app#8", "pr", "Speed up the sample parser");
    for (id, evidence, events, log) in [
        ("rust29f-evidence-marked", "", marked.as_str(), true),
        (
            "rust29f-evidence-replaced",
            old_form.as_str(),
            replaced.as_str(),
            false,
        ),
        ("rust29f-evidence-noted", &(noted + &shipped), "", true),
    ] {
        let h = started(Setup {
            id,
            cli: &[ARGS],
            files: &[PLAIN],
        });
        plant(&h, &[("work/tasks.yaml", TASKS)]);
        for (rel, text) in [
            ("work/evidence.jsonl", evidence),
            ("work/feed/events.jsonl", events),
        ] {
            if !text.is_empty() {
                plant(&h, &[(rel, text)]);
            }
        }
        edit_state(&h, |state| {
            state.insert("state".into(), "on".into());
        });
        // With a saved log, only the new rows bring the rebuild.
        if !log {
            let _ = std::fs::remove_file(h.data.join("day/log-2026-11-30.md"));
        }
        age_cursors(&h);
        same_turn(&h, id);
        let results = std::fs::read_to_string(h.data.join("day/2026-11-30.jsonl")).unwrap();
        assert!(results.contains("\"evidence\""), "{id}: {results}");
    }
}

/// Settings of daily use that no turn reads, beside three the turn honors:
/// the question budget, the done-elsewhere switch and the pop-up backend.
#[test]
fn a_work_turn_serves_daily_settings_like_python() {
    strict(NOW);
    let settings = concat!(
        "agent_keep_days: 3\n",
        "agent_quiet_minutes: 30\n",
        "checkup_artifact_url: ''\n",
        "feed_ask_overdue_hours: 4\n",
        "feed_keep_days: 10\n",
        "growth_share_max: 60\n",
        "inbox_expire_done: false\n",
        "inbox_group_min: 4\n",
        "live_source_max_age_minutes: 20\n",
        "notify_backend: terminal-notifier\n",
        "notify_batch_minutes: 5\n",
        "notify_daily_cap: 3\n",
        "notify_events: false\n",
        "notify_min_priority: 3\n",
        "notify_quiet_hours: ''\n",
        "notify_snooze_minutes: 30\n",
        "outlook_client_id: ''\n",
        "outlook_tenant: ''\n",
        "pm_report_title: Sample update\n",
        "pro_data_url: ''\n",
        "project_memory_sync: false\n",
        "project_priority:\n- sample=*parser*\n",
        "questions_per_day: 1\n",
        "standup_days:\n- 0\n- 2\n",
        "standup_me:\n- sample\n",
        "standup_minutes: 20\n",
        "standup_proof_minutes: 30\n",
        "standup_time: '09:30'\n",
        "standup_tz: ''\n",
        "standup_window: since-last\n",
        "time_baseline_day_log: 5\n",
        "time_baseline_pm_update: 5\n",
        "work_checkouts:\n- careerbrew\n",
        "work_claim_minutes: 20\n",
        "work_days:\n- 0\n- 1\n- 2\n- 3\n",
        "work_session_cap: 2\n",
        "work_signin_probe: ''\n",
        "work_slow_percent: 300\n",
        "work_step_timeout: 20\n",
        "work_wrap_minutes: 15\n",
    );
    let shipped = |n: u8| {
        format!("{{\"id\": \"pr:example/app#{n}\", \"at\": \"2026-11-30T08:10:00\", \"kind\": \"pr\", \"title\": \"Sample change number {n}\", \"source\": \"evidence\", \"origin\": \"user\"}}\n")
    };
    let results = shipped(1) + &shipped(2);
    let id = "rust29f-daily-settings";
    // Pop-ups are on and both tools are installed: `auto` would pick alerter,
    // so the turn's event shows that `notify_backend` is honored.
    let mut h = home(
        Setup {
            id,
            cli: &[ARGS],
            files: &[PLAIN],
        },
        true,
    );
    native_checkout(&mut h);
    fake_tools(&mut h, &[("alerter", "exit 1")]);
    // By default the merged pull request would expire this proposal.
    let tasks = proposed("Merge sample/demo#1");
    let merged = "{\"at\": \"2026-11-30T08:00:00Z\", \"id\": \"m1\", \"kind\": \"merge\", \"origin\": \"user\", \"source\": \"github\", \"status\": \"merged\", \"title\": \"sample/demo#1\", \"url\": \"https://example.invalid/pr/1\"}\n";
    plant(
        &h,
        &[
            ("work/tasks.yaml", tasks.as_str()),
            ("work/feed/events.jsonl", merged),
            ("day/2026-11-30.jsonl", results.as_str()),
            ("settings.yaml", settings),
        ],
    );
    edit_state(&h, |state| {
        state.insert("state".into(), "on".into());
    });
    let _ = std::fs::remove_file(h.data.join("day/log-2026-11-30.md"));
    age_cursors(&h);
    same_turn(&h, id);
    let inbox = std::fs::read_to_string(h.data.join("day/inbox.json")).unwrap();
    assert_eq!(inbox.matches("\"question\"").count(), 1, "{inbox}");
    assert!(inbox.contains("agent-task-"), "{inbox}");
    assert!(!inbox.contains("\"expired\""), "{inbox}");
    let events = std::fs::read_to_string(h.data.join("logs/events.jsonl")).unwrap();
    assert!(
        events
            .lines()
            .any(|row| row.contains("notify.check") && row.contains("terminal-notifier")),
        "{events}"
    );
}

/// Three dismissed goals rank a new goal below the impact question, until a
/// signal reset forgets them.
#[test]
fn a_work_turn_weighs_decisions_after_a_signal_reset_like_python() {
    strict(NOW);
    let dismissed: Vec<serde_json::Value> = ["a", "b", "c"]
        .iter()
        .map(|id| {
            serde_json::json!({"id": id, "type": "proposal", "kind": "goal", "status": "dismissed",
                "data": {}, "decided_at": "2026-11-18T10:00:00-05:00"})
        })
        .collect();
    let decided = serde_json::json!({ "items": dismissed }).to_string();
    let reset = r#"{"resets": {"goal|careerbrew": "2026-11-20T10:00:00-05:00"}}"#;
    for (id, resets, goal_first) in [
        ("rust29f-resets", Some(reset), true),
        ("rust29f-resets-none", None, false),
    ] {
        let h = started(Setup {
            id,
            cli: &[ARGS],
            files: &[PLAIN],
        });
        let tasks = TASKS.replace("status: open", "status: done");
        plant(
            &h,
            &[
                ("work/tasks.yaml", tasks.as_str()),
                ("day/2026-11-30.jsonl", SHIPPED),
                ("day/inbox.json", decided.as_str()),
            ],
        );
        if let Some(resets) = resets {
            plant(&h, &[("day/signal-resets.json", resets)]);
        }
        edit_state(&h, |state| {
            state.insert("state".into(), "on".into());
        });
        let _ = std::fs::remove_file(h.data.join("day/log-2026-11-30.md"));
        age_cursors(&h);
        same_turn(&h, id);
        let inbox = std::fs::read_to_string(h.data.join("day/inbox.json")).unwrap();
        let goal = inbox.find("\"goal-").expect(&inbox);
        let impact = inbox.find("\"impact-").expect(&inbox);
        assert_eq!(goal < impact, goal_first, "{id}: {inbox}");
    }
}

/// An agent's proposed task, which the inbox offers as a plan proposal.
fn proposed(title: &str) -> String {
    format!("{TASKS}- id: t2\n  title: {title}\n  status: proposed\n  why: A sample reason\n  source: agent\n")
}

/// The inbox offers a task for each reviewed ask that is still open, and
/// drops the one whose ask is gone.
#[test]
fn a_work_turn_proposes_feed_tasks_like_python() {
    strict(NOW);
    let ask = |id: &str, more: serde_json::Value| {
        let mut row = serde_json::json!({"id": id, "at": "2026-11-30T08:00:00Z", "kind": "review",
            "origin": "user", "source": "github", "title": format!("Sample ask {id}"),
            "url": format!("https://example.invalid/demo/sample/pull/{}", &id[1..]),
            "agent_analysis": {"needs_user": true, "project": "sample",
                "summary": format!("Answer sample ask {id}")}});
        for (key, value) in more.as_object().unwrap() {
            row[key] = value.clone();
        }
        format!("{row}\n")
    };
    let reply = "{\"actor\": \"me\", \"at\": \"2026-11-30T09:00:00Z\", \"id\": \"m2\", \"kind\": \"review\", \"origin\": \"user\", \"source\": \"github\", \"title\": \"Sample reply\", \"url\": \"https://example.invalid/demo/sample/pull/2\"}\n";
    let events = [
        ask("e1", serde_json::json!({})),
        ask("e2", serde_json::json!({})),
        ask("e3", serde_json::json!({"personal": true})),
        ask("e4", serde_json::json!({"ask_mark": "done"})),
        reply.to_owned(),
    ]
    .concat();
    let saved = "{\"items\": [{\"id\": \"feed-task-gone\", \"type\": \"proposal\", \"kind\": \"feed-task\", \"status\": \"open\", \"text\": \"An old ask\", \"data\": {}}]}";
    let id = "rust29f-feed-task";
    let h = started(Setup {
        id,
        cli: &[ARGS],
        files: &[PLAIN],
    });
    let tasks = proposed("A sample follow up");
    plant(
        &h,
        &[
            ("work/tasks.yaml", tasks.as_str()),
            ("work/feed/events.jsonl", events.as_str()),
            ("day/inbox.json", saved),
        ],
    );
    edit_state(&h, |state| {
        state.insert("state".into(), "on".into());
    });
    let _ = std::fs::remove_file(h.data.join("day/log-2026-11-30.md"));
    age_cursors(&h);
    same_turn(&h, id);
    let inbox = std::fs::read_to_string(h.data.join("day/inbox.json")).unwrap();
    assert_eq!(inbox.matches("\"feed-task-").count(), 1, "{inbox}");
    assert!(inbox.contains("Answer sample ask e1"), "{inbox}");
}

/// Three marks or dismissed notices from one place make a feed rule
/// proposal, unless the owner's rule covers the place.
#[test]
fn a_work_turn_proposes_feed_rules_like_python() {
    strict(NOW);
    let mut events = String::new();
    let mut add = |id: String, more: serde_json::Value| {
        let mut row = serde_json::json!({"id": id, "at": "2026-11-30T08:00:00Z", "kind": "message",
            "origin": "user", "source": "slack", "title": "A sample message"});
        for (key, value) in more.as_object().unwrap() {
            row[key] = value.clone();
        }
        events.push_str(&format!("{row}\n"));
    };
    for n in 1..=3 {
        let place = serde_json::json!({"channel": "Sample [1]?", "ask_mark": "not-ask"});
        add(format!("a{n}"), place);
        add(
            format!("b{n}"),
            serde_json::json!({"from": "Sample Person", "marked": true}),
        );
        add(
            format!("c{n}"),
            serde_json::json!({"channel": "Covered-room", "ask_mark": "not-ask"}),
        );
        add(format!("d{n}"), serde_json::json!({"channel": "noticed"}));
    }
    let notice = |n: u8, more: serde_json::Value| {
        let mut row = serde_json::json!({"id": format!("n{n}"), "key": format!("feed:d{n}"),
            "status": "dismissed"});
        for (key, value) in more.as_object().unwrap() {
            row[key] = value.clone();
        }
        row
    };
    let notices = serde_json::json!({"items": [
        notice(1, serde_json::json!({"ref": "d1"})),
        notice(2, serde_json::json!({"refs": ["a1", "d2"]})),
        notice(3, serde_json::json!({"refs": [], "ref": "d3"})),
    ]})
    .to_string();
    let rules = "rules:\n- when: {source: 'sla*', channel: 'covered-*'}\n  triage: fyi\n";
    let id = "rust29f-feed-rules";
    let h = started(Setup {
        id,
        cli: &[ARGS],
        files: &[PLAIN],
    });
    plant(
        &h,
        &[
            ("work/tasks.yaml", TASKS),
            ("work/feed/events.jsonl", events.as_str()),
            ("work/feed-rules.yaml", rules),
            ("day/notifications.json", notices.as_str()),
        ],
    );
    edit_state(&h, |state| {
        state.insert("state".into(), "on".into());
    });
    let _ = std::fs::remove_file(h.data.join("day/log-2026-11-30.md"));
    age_cursors(&h);
    same_turn(&h, id);
    let inbox = std::fs::read_to_string(h.data.join("day/inbox.json")).unwrap();
    assert_eq!(inbox.matches("\"feed-rule-").count(), 3, "{inbox}");
}

/// The turn learns the sent updates: a saved text, and an own message the
/// feed keeps from an earlier day. A promise in it makes the project file.
#[test]
fn a_work_turn_learns_sent_updates_like_python() {
    strict(NOW);
    let shown = r#"{"raw": "sample: shipped the parser.", "shown": "sample: shipped the parser."}"#;
    let saved = "sample: shipped the parser; next: write the parser notes.\n";
    let event = "{\"actor\": \"me\", \"at\": \"2026-11-26T12:00:00Z\", \"channel\": \"sample-updates\", \"id\": \"s1\", \"kind\": \"message\", \"origin\": \"user\", \"source\": \"slack\", \"title\": \"A sample update\"}\n";
    let original = "{\"id\": \"s1\", \"text\": \"sample: shipped the parser and its tests.\"}\n";
    for (id, files, log) in [
        (
            "rust29f-sent-saved",
            &[
                ("day/pm-shown-2026-11-30.json", shown),
                ("day/pm-sent-2026-11-30.md", saved),
                (
                    "day/pm-sent-receipt-2026-11-29.json",
                    r#"{"id": "not a receipt"}"#,
                ),
                (
                    "day/pm-resets.json",
                    r#"{"sample": "2026-11-20T10:00:00+00:00"}"#,
                ),
            ][..],
            false,
        ),
        (
            "rust29f-sent-feed",
            &[
                ("settings.yaml", "pm_slack: '#sample-updates'\n"),
                ("day/pm-shown-2026-11-26.json", shown),
                ("work/feed/events.jsonl", event),
                ("work/feed/originals.jsonl", original),
            ][..],
            false,
        ),
        (
            "rust29f-sent-kept-log",
            &[
                ("day/pm-shown-2026-11-30.json", shown),
                ("day/pm-sent-2026-11-30.md", saved),
            ][..],
            true,
        ),
        (
            "rust29f-sent-promise",
            &[
                ("day/pm-shown-2026-11-30.json", shown),
                (
                    "day/pm-sent-2026-11-30.md",
                    "sample: shipped the parser.\n\nTomorrow\n- write the parser notes\n",
                ),
            ][..],
            false,
        ),
    ] {
        let h = started(Setup {
            id,
            cli: &[ARGS],
            files: &[PLAIN],
        });
        plant(&h, &[("work/tasks.yaml", TASKS)]);
        plant(&h, files);
        edit_state(&h, |state| {
            state.insert("state".into(), "on".into());
        });
        if !log {
            let _ = std::fs::remove_file(h.data.join("day/log-2026-11-30.md"));
        }
        age_cursors(&h);
        same_turn(&h, id);
        let history = std::fs::read_to_string(h.data.join("day/pm-edits.jsonl")).unwrap();
        assert!(history.contains("\"sent\""), "{id}: {history}");
        let promised = h.data.join("work/projects.yaml").exists();
        assert_eq!(promised, id == "rust29f-sent-promise", "{id}");
    }
}

/// `_merge` hides or marks a proposal that is done elsewhere, and asks no
/// impact question that a noted result answers.
#[test]
fn a_work_turn_checks_what_is_done_elsewhere_like_python() {
    strict(NOW);
    let merged = "{\"at\": \"2026-11-30T08:00:00Z\", \"id\": \"m1\", \"kind\": \"merge\", \"origin\": \"user\", \"source\": \"github\", \"status\": \"merged\", \"title\": \"sample/demo#1\", \"url\": \"https://example.invalid/pr/1\"}\n";
    let reviewed = "{\"actor\": \"me\", \"at\": \"2026-11-30T08:00:00Z\", \"id\": \"r1\", \"kind\": \"review\", \"origin\": \"user\", \"source\": \"github\", \"title\": \"sample/demo#1\", \"url\": \"not a web address\"}\n";
    let closed = "{\"at\": \"2026-11-27T08:20:00-05:00\", \"id\": \"pr:sample/demo#1\", \"kind\": \"pr\", \"origin\": \"user\", \"state\": \"merged\", \"tags\": [], \"title\": \"A sample change\"}\n";
    let noted = "{\"at\": \"2026-11-27T08:20:00-05:00\", \"id\": \"note:impact\", \"impact\": \"half the time\", \"kind\": \"note\", \"origin\": \"user\", \"tags\": [], \"title\": \"Ship the parser cleanup\"}\n";
    let results = "day/2026-11-30.jsonl";
    for (id, title, rel, text, shows, hides) in [
        (
            "rust29f-done-feed",
            "Merge sample/demo#1",
            "work/feed/events.jsonl",
            merged,
            "\"expired\"",
            "maybe_done",
        ),
        (
            "rust29f-done-review",
            "Review sample/demo#1",
            "work/feed/events.jsonl",
            reviewed,
            "maybe_done",
            "\"expired\"",
        ),
        (
            "rust29f-done-evidence",
            "Merge sample/demo#1",
            "work/evidence.jsonl",
            closed,
            "\"expired\"",
            "maybe_done",
        ),
        (
            "rust29f-done-noted",
            "Merge sample/demo#1",
            "work/evidence.jsonl",
            noted,
            "agent-task-",
            "impact-",
        ),
    ] {
        let h = started(Setup {
            id,
            cli: &[ARGS],
            files: &[PLAIN],
        });
        let tasks = proposed(title);
        plant(&h, &[("work/tasks.yaml", tasks.as_str()), (rel, text)]);
        if id == "rust29f-done-noted" {
            plant(&h, &[(results, SHIPPED)]);
        }
        edit_state(&h, |state| {
            state.insert("state".into(), "on".into());
        });
        // A turn rebuilds the inbox when today's log is missing. This goes
        // before `age_cursors`, which keeps the home each turn starts from.
        let _ = std::fs::remove_file(h.data.join("day/log-2026-11-30.md"));
        age_cursors(&h);
        same_turn(&h, id);
        let inbox = std::fs::read_to_string(h.data.join("day/inbox.json")).unwrap();
        assert!(inbox.contains(shows), "{id}: {inbox}");
        assert!(!inbox.contains(hides), "{id}: {inbox}");
    }
}

/// An edited settings file is normal use: a missing key reads as its
/// default, and a key no turn reads changes nothing.
#[test]
fn a_work_turn_reads_edited_settings_like_python() {
    strict(NOW);
    for (id, settings) in [
        ("rust29f-settings-empty", "{}\n"),
        ("rust29f-settings-zone", "timezone: Europe/Berlin\n"),
        (
            "rust29f-settings-unread",
            "work_start: '08:00'\nweb_cache_seconds: 5\nindie_roots: ~/apps\nstt_model: base\nfirst_run_checklist: false\ntelemetry_consent: 'no'\n",
        ),
    ] {
        let h = started(Setup {
            id,
            cli: &[ARGS],
            files: &[PLAIN],
        });
        plant(
            &h,
            &[("work/tasks.yaml", TASKS), ("settings.yaml", settings)],
        );
        edit_state(&h, |state| {
            state.insert("state".into(), "on".into());
        });
        age_cursors(&h);
        same_turn(&h, id);
    }
}

/// The text `watch._daily_scan` notifies for 0, 1 and 2 new postings. The
/// pop-up is macOS only, so the native text is compared with these answers in
/// the unit test beside `scan_notice`.
#[test]
fn the_scan_notice_is_recorded() {
    strict(NOW);
    let h = started(Setup {
        id: "rust29f-scan-notice",
        cli: &[ARGS],
        files: &[PLAIN],
    });
    for n in [0, 1, 2] {
        let said = oracle::answer(&format!("scan-notice/{n}"), serde_json::json!(n), || {
            let code = format!(
                "from careerbrew.day import watch\nfrom careerbrew.jobs import career_ops\ncareer_ops.daily_scan = lambda: {{'added': {n}}}\nwatch.notify = lambda text: print(text, end='')\nwatch._daily_scan()"
            );
            let mut cmd = std::process::Command::new(repo().join(".venv/bin/python"));
            cmd.args(["-c", &code]);
            base(&mut cmd, &h);
            let output = cmd.output().unwrap();
            assert!(output.status.success(), "{output:?}");
            serde_json::json!(String::from_utf8(output.stdout).unwrap())
        });
        let text = said.as_str().unwrap();
        assert_eq!(text.is_empty(), n == 0, "{n}: {text}");
    }
}

/// A real rebuild leaves sharing off when the owner has never enabled it.
#[test]
fn a_work_turn_leaves_weekly_sharing_off_by_default() {
    strict(NOW);
    let mut h = started(Setup {
        id: "map-b2-weekly-off",
        cli: &[ARGS],
        files: &[PLAIN],
    });
    let out = h.home.join("weekly");
    with_env(&mut h, "CAREERBREW_METRICS_DIR", out.to_str().unwrap());
    plant(&h, &[("work/tasks.yaml", TASKS)]);
    let _ = std::fs::remove_file(h.data.join("day/log-2026-11-30.md"));
    edit_state(&h, |state| {
        state.insert("state".into(), "on".into());
    });
    age_cursors(&h);
    same_turn(&h, "map-b2-weekly-off");
    assert!(!out.exists());
    assert!(!h.data.join("metrics-share.json").exists());
}

/// With `metrics_share` on, a rebuild writes the week's numbers once.
#[test]
fn a_work_turn_writes_the_weekly_numbers_like_python() {
    strict(NOW);
    let mut h = started(Setup {
        id: "rust29f-weekly",
        cli: &[ARGS],
        files: &[PLAIN],
    });
    let out = h.home.join("weekly");
    with_env(&mut h, "CAREERBREW_METRICS_DIR", out.to_str().unwrap());
    // A kept machine id, so both sides write the same one.
    plant(
        &h,
        &[
            ("work/tasks.yaml", TASKS),
            (
                "metrics-share.json",
                "{\"machine_id\": \"0123456789abcdef\"}",
            ),
        ],
    );
    let settings = h.data.join("settings.yaml");
    let mut text = std::fs::read_to_string(&settings).unwrap_or_default();
    text.push_str("metrics_share: true\n");
    std::fs::write(settings, text).unwrap();
    // No log for today, so the turn rebuilds.
    let _ = std::fs::remove_file(h.data.join("day/log-2026-11-30.md"));
    edit_state(&h, |state| {
        state.insert("state".into(), "on".into());
    });
    age_cursors(&h);
    same_turn(&h, "rust29f-weekly");
    let turn = one_turn(&h, &Side::Native);
    assert!(
        turn.events.iter().any(|e| e.contains("metrics.weekly")),
        "{:?}",
        turn.events
    );
    let file = out.join("weekly-2026-W49.json");
    assert!(file.is_file());
    // The next turn rebuilds again and leaves the week's file alone.
    std::fs::write(&file, "kept\n").unwrap();
    // It holds the measured CPU time, and a turn that owes no file leaves it.
    std::fs::remove_file(h.data.join("review.jsonl")).unwrap();
    let _ = std::fs::remove_file(h.data.join("day/log-2026-11-30.md"));
    edit_state(&h, |state| {
        for name in ["code_stamp", "pid", "started_at"] {
            state.remove(name);
        }
    });
    let _ = std::fs::remove_file(h.data.join("day/watch.loop.lock"));
    age_cursors(&h);
    same_turn(&h, "rust29f-weekly-again");
}

/// The watcher's turn in a home with tasks re-plans after a ladder change,
/// with the full planner.
#[test]
fn a_work_turn_replans_after_a_ladder_change_like_python() {
    strict(NOW);
    let mut h = started(Setup {
        id: "rust29f-work-ladder",
        cli: &[ARGS],
        files: &[PLAIN],
    });
    with_env(&mut h, "CAREERBREW_LLM", "off");
    std::fs::write(h.data.join("work/tasks.yaml"), TASKS).unwrap();
    edit_state(&h, |state| {
        state.insert("state".into(), "on".into());
    });
    edit_snapshot(&h, |snapshot| {
        snapshot["ladders"]["generic-swe"] = "0000000000000000".into();
    });
    age_cursors(&h);
    let turn = one_turn(&h, &Side::Native);
    assert!(
        turn.events.iter().any(|e| e.contains("work.promo")),
        "{:?}",
        turn.events
    );
    same_turn(&h, "rust29f-work-ladder");
}

/// A changed ladder or plugin set re-assesses the promotion case before the
/// page: the start writes the document, its coverage row and the plan, and
/// the start after it serves the home with those files.
#[test]
fn a_replan_change_is_served_like_python() {
    type Edit = fn(&mut serde_json::Value);
    let ladder: Edit = |snapshot| {
        snapshot["ladders"]["generic-swe"] = "0000000000000000".into();
    };
    // A plugin of the stored source set that is gone.
    let plugin: Edit = |snapshot| {
        snapshot["plugins"]["zz-synthetic"] = "0000000000000000".into();
    };
    let both: Edit = |snapshot| {
        snapshot["ladders"]["generic-swe"] = "0000000000000000".into();
        snapshot["plugins"]["zz-synthetic"] = "0000000000000000".into();
    };
    strict(NOW);
    for (id, files, edit) in [
        ("rust29f-both", &[PLAIN][..], both),
        ("rust29f-ladder-plain", &[PLAIN][..], ladder),
        ("rust29f-ladder-sealed", &[][..], ladder),
        ("rust29f-plugin-gone", &[PLAIN][..], plugin),
    ] {
        let mut h = started(Setup {
            id,
            cli: &[ARGS],
            files,
        });
        with_env(&mut h, "CAREERBREW_LLM", "off");
        edit_snapshot(&h, edit);
        age_cursors(&h);
        let want = run(&h, ARGS, &Side::Native, false);
        assert!(
            want.events.iter().any(|e| e.contains("work.promo")),
            "{id}: {:?}",
            want.events
        );
        assert!(want.stdout.contains("start: ok"), "{id}: {}", want.stdout);
        same(&h, ARGS, false, id);
        age_cursors(&h);
        same(&h, ARGS, false, &format!("{id}-again"));
    }
}

fn ladder_changed(snapshot: &mut serde_json::Value) {
    snapshot["ladders"]["generic-swe"] = "0000000000000000".into();
}

/// The local route of `config/models.yaml`. `start` serves only the checkout
/// it was built from, so the fake model listens where that file points.
const LOCAL_MODEL: &str = "localhost:11434";

/// A home that may reach the local route.
fn local_model_home(id: &'static str) -> Home {
    let mut h = started(Setup {
        id,
        cli: &[ARGS],
        files: &[PLAIN],
    });
    with_env(&mut h, MODEL_SERVERS, LOCAL_MODEL);
    with_env(&mut h, "NO_PROXY", "*");
    h
}

/// A model reply with no choice marks the source and adds no result row: the
/// start counts 0 and keeps the saved log, and so does the watcher's turn of
/// a home with tasks. One test, because the route has one port.
#[test]
fn a_failed_replan_counts_nothing_like_python() {
    // Both addresses of `localhost`, so no call reaches a real local model.
    let [asked, asked6] = ["127.0.0.1:11434", "[::1]:11434"].map(|address| {
        let listener = std::net::TcpListener::bind(address).unwrap();
        model::serve(listener, "200 OK", serde_json::json!({"choices": []})).1
    });
    strict(NOW);
    let h = local_model_home("rust29f-model-fails");
    edit_snapshot(&h, ladder_changed);
    age_cursors(&h);
    let want = run(&h, ARGS, &Side::Native, false);
    assert!(
        want.events.iter().any(|e| e.contains("day.source.error")),
        "{:?}",
        want.events
    );
    assert!(
        !h.data.join("day/2026-11-30.jsonl").exists(),
        "a failed re-plan adds no result"
    );
    same(&h, ARGS, false, "rust29f-model-fails");

    // A quiet watcher has no startup page to preview. A failed model leaves the old goal intact.
    let h = local_model_home("quiet-watch-goal");
    let mut inbox: serde_json::Value =
        serde_json::from_str(&saved_text(&h, "day/inbox.json")).unwrap();
    inbox["items"][0]["id"] = "previous-goal".into();
    std::fs::write(h.data.join("day/inbox.json"), inbox.to_string()).unwrap();
    edit_snapshot(&h, ladder_changed);
    age_cursors(&h);
    let turn = run(&h, &["day", "watch", "once"], &Side::Native, false);
    assert_eq!(turn.code, Some(0), "{turn:?}");
    assert!(
        turn.events
            .iter()
            .any(|e| e.contains("day.source.error") && e.contains("changes")),
        "{:?}",
        turn.events
    );
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&saved_text(&h, "day/inbox.json")).unwrap(),
        inbox
    );

    let h = local_model_home("rust29f-work-model-fails");
    std::fs::write(h.data.join("work/tasks.yaml"), TASKS).unwrap();
    edit_state(&h, |state| {
        state.insert("state".into(), "on".into());
    });
    edit_snapshot(&h, ladder_changed);
    age_cursors(&h);
    let turn = one_turn(&h, &Side::Native);
    assert!(
        turn.events.iter().any(|e| e.contains("day.source.error")),
        "{:?}",
        turn.events
    );
    same_turn(&h, "rust29f-work-model-fails");
    let calls =
        |count: &std::sync::atomic::AtomicUsize| count.load(std::sync::atomic::Ordering::SeqCst);
    assert!(calls(&asked) + calls(&asked6) > 0);
}

/// A re-plan the refresh cannot serve: a folder where the promotion document
/// goes. The start hands over before any write.
#[test]
fn a_replan_beside_a_folder_at_its_document_goes_to_python() {
    strict(NOW);
    let mut h = started(Setup {
        id: "rust29f-blocked",
        cli: &[ARGS],
        files: &[PLAIN],
    });
    with_env(&mut h, "CAREERBREW_LLM", "off");
    std::fs::create_dir_all(h.data.join("out/promo-generic-swe-senior.md")).unwrap();
    edit_snapshot(&h, ladder_changed);
    age_cursors(&h);
    let tree = || {
        let mut rows = Vec::new();
        walk(&h.data, &h.data, &mut rows);
        rows
    };
    let before = tree();
    assert_refused(&h, ARGS, "a folder at the promotion document");
    assert_eq!(tree(), before, "a handed-over start writes nothing");
}

/// An append matches existing results by id, unlike the status summary.
#[test]
fn a_change_beside_a_result_with_no_id_stops_before_writing() {
    strict(NOW);
    let h = started(Setup {
        id: "rust29f-ladder",
        cli: &[ARGS],
        files: &[PLAIN],
    });
    let row = "{\"at\": \"2026-11-30T08:10:00\", \"kind\": \"pivot\", \"title\": \"old\", \"source\": \"changes\", \"origin\": \"user\"}\n";
    std::fs::create_dir_all(h.data.join("day")).unwrap();
    std::fs::write(h.data.join("day/2026-11-30.jsonl"), row).unwrap();
    edit_snapshot(&h, move_companies);
    age_cursors(&h);
    keep(&h);
    assert_ended_unwritten(&h, ARGS, 1, "a result row with no id");
    let mut cmd = std::process::Command::new(BIN);
    base(&mut cmd, &h);
    let out = cmd.args(ARGS).output().unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert!(out.stdout.is_empty());
    assert_eq!(out.stderr,b"error: day/2026-11-30.jsonl, line 1: missing or invalid result id (fix: restore it from a backup). Nothing was changed.\n");
}

/// A first start that stopped half-way through `init`: some examples are
/// written and `profile.yaml` is not. The next start writes the rest.
#[test]
fn a_start_finishes_a_half_made_data_folder_like_python() {
    strict(NOW);
    let h = started(Setup {
        id: "rust29f-half-init",
        cli: &[&["init"]],
        files: &[PLAIN],
    });
    remove(&h, &["profile.yaml", "work/sources.yaml", "mail.yaml"]);
    same(&h, ARGS, false, "half init");
}

/// An install that lost example files but kept `profile.yaml`: no `init`
/// runs and the start serves the folder as it is.
#[test]
fn a_start_serves_an_install_with_missing_examples_like_python() {
    strict(NOW);
    let h = started(Setup {
        id: "rust29f-lost-examples",
        cli: &[&["init"]],
        files: &[PLAIN],
    });
    remove(&h, &["settings.yaml", "day/calendars.yaml", "mail.yaml"]);
    same(&h, ARGS, false, "lost examples");
}

/// Delete data files from the home and from the copy each side restores.
fn remove(h: &Home, rels: &[&str]) {
    for rel in rels {
        std::fs::remove_file(h.data.join(rel)).unwrap();
    }
    let live = h.home.parent().unwrap();
    let snap = live.with_file_name("snap");
    std::fs::remove_dir_all(&snap).unwrap();
    copy_tree(live, &snap);
}

/// Two projects as `work project` writes them: a source checked this week,
/// one never checked, two proposed sources and no notes file.
const PROJECTS: &str = "projects:\n  parser:\n    sources:\n    - {kind: tracker, ref: PAR-1, checked_at: '2026-11-29T09:00:00+00:00', status: ''}\n    - {kind: tracker, ref: PAR-9, checked_at: null, status: ''}\n    tasks: [t1]\n    proposed:\n    - {kind: tracker, ref: PAR-3, title: Synthetic child ticket, parent: PAR-1}\n    - {kind: repo, ref: example/app, via: memory}\n  docs:\n    sources: []\n    parent: parser\n";
/// A project whose notes file holds a status line and a new ticket.
const NOTED: &str = "projects:\n  parser:\n    sources:\n    - {kind: tracker, ref: PAR-1, checked_at: '2026-11-29T09:00:00+00:00', status: ''}\n    memory: '~/notes/parser.md'\n    tasks: []\n";
const NOTES: &str = "# Parser\n\nstatus: in review\n\n- PAR-7 follow-up\n";
/// A pull request with a known and an unknown ticket, and a commit.
const TICKETS: &str = "{\"id\": \"pr:example/app#7\", \"at\": \"2026-11-30T08:10:00\", \"kind\": \"pr\", \"title\": \"PAR-1 PAR-2: Ship the parser cleanup\", \"source\": \"evidence\", \"origin\": \"user\"}\n{\"id\": \"commit:abc\", \"at\": \"2026-11-30T08:20:00\", \"kind\": \"commit\", \"title\": \"PAR-4 PAR-2 tidy\", \"source\": \"evidence\", \"origin\": \"user\"}\n";

/// A work turn beside a project file: the notes file is read, a stale source
/// is marked unread, and the inbox asks and proposes what the projects give.
#[test]
fn a_work_turn_with_a_project_file_is_like_python() {
    strict(NOW);
    for (id, projects) in [
        ("rust29f-projects", PROJECTS),
        ("rust29f-projects-notes", NOTED),
        ("rust29f-projects-none", "projects: {}\n"),
    ] {
        let h = started(Setup {
            id,
            cli: &[ARGS],
            files: &[PLAIN],
        });
        plant(
            &h,
            &[
                ("work/tasks.yaml", TASKS),
                ("work/projects.yaml", projects),
                ("day/2026-11-30.jsonl", TICKETS),
            ],
        );
        // This recording exercises a quiet turn with an up-to-date log.
        // Newer results intentionally trigger recovery in Rust (#3212).
        std::fs::File::open(h.data.join("day/2026-11-30.jsonl"))
            .unwrap()
            .set_modified(std::time::UNIX_EPOCH)
            .unwrap();
        std::fs::create_dir_all(h.home.join("notes")).unwrap();
        std::fs::write(h.home.join("notes/parser.md"), NOTES).unwrap();
        edit_state(&h, |state| {
            state.insert("state".into(), "on".into());
        });
        age_cursors(&h);
        same_turn(&h, id);
    }
}

/// Notes with CRLF and lone CR line ends, which Python reads as LF.
const NOTES_CRLF: &str = "# Parser\r\n\r\nstatus: in review\r\r- PAR-7 follow-up\r\n";

/// A home beside a project file with no day log yet, so the turn rebuilds it.
fn unbuilt_project_home(id: &'static str, projects: &str, notes: &str) -> Home {
    let h = started(Setup {
        id,
        cli: &[ARGS],
        files: &[PLAIN],
    });
    remove(&h, &["day/log-2026-11-30.md"]);
    plant(
        &h,
        &[
            ("work/tasks.yaml", TASKS),
            ("work/projects.yaml", projects),
            ("day/2026-11-30.jsonl", TICKETS),
        ],
    );
    std::fs::create_dir_all(h.home.join("notes")).unwrap();
    std::fs::write(h.home.join("notes/parser.md"), notes).unwrap();
    edit_state(&h, |state| {
        state.insert("state".into(), "on".into());
    });
    age_cursors(&h);
    h
}

/// The rebuild beside a project file: source proposals, stale marks, the
/// ticket question, and a notes import followed by the rebuild.
#[test]
fn a_work_turn_that_rebuilds_beside_a_project_file_is_like_python() {
    strict(NOW);
    for (id, projects, notes) in [
        ("rust29f-projects-rebuild", PROJECTS, NOTES),
        ("rust29f-projects-rebuild-notes", NOTED, NOTES),
        ("rust29f-projects-rebuild-crlf", NOTED, NOTES_CRLF),
    ] {
        same_turn(&unbuilt_project_home(id, projects, notes), id);
    }
}

/// A damaged record of the notes files fails the `memory` source only.
#[test]
fn a_work_turn_with_a_damaged_notes_record_is_like_python() {
    strict(NOW);
    // An empty list is no damage: Python reads it as no record.
    for (id, record) in [
        ("rust29f-projects-damaged-sync", "{"),
        ("rust29f-projects-empty-sync", "[]"),
    ] {
        let h = unbuilt_project_home(id, NOTED, NOTES);
        plant(&h, &[("work/memory-sync.json", record)]);
        keep(&h);
        same_turn(&h, id);
    }
}

/// A note written for an event that is personal now is removed, and logged.
#[test]
fn a_work_turn_that_forgets_a_personal_note_is_like_python() {
    strict(NOW);
    let id = "rust29f-projects-forget";
    let line = "- 2026-11-28 github: Sample private page";
    let notes = format!("# Parser\n\n## 2026-11-28 work tools: 1 new item(s)\n{line}\n");
    let h = unbuilt_project_home(id, NOTED, &notes);
    let path = h.home.join("notes/parser.md").canonicalize().unwrap();
    let record = serde_json::json!({"files": {path.to_str().unwrap(): {
        "hash": careerbrew_memory::digest(&notes),
        "notes": {careerbrew_memory::digest("feed-1"): [careerbrew_memory::digest(line), "2026-11-28"]},
        "own": [],
    }}});
    let event = "{\"at\": \"2026-11-28T08:20:00Z\", \"id\": \"feed-1\", \"kind\": \"review\", \"origin\": \"user\", \"personal\": true, \"source\": \"github\", \"title\": \"Sample private page\", \"triage\": \"fyi\"}\n";
    plant(
        &h,
        &[
            ("work/memory-sync.json", &record.to_string()),
            ("work/feed/events.jsonl", event),
        ],
    );
    keep(&h);
    same_turn_except(&h, id, &["work/memory-sync.json"]);
    // Intentional difference (#3216): the native record keeps the event and
    // date with no line, so that Undo can restore the note.
    let saved = std::fs::read_to_string(h.data.join("work/memory-sync.json")).unwrap();
    let saved: serde_json::Value = serde_json::from_str(&saved).unwrap();
    let notes = &saved["files"][path.to_str().unwrap()]["notes"];
    assert_eq!(
        *notes,
        serde_json::json!({careerbrew_memory::digest("feed-1"): [null, "2026-11-28"]})
    );
}

/// What the notes add outside printable ASCII is served, and a `%` host.
#[test]
fn a_notes_file_that_adds_a_ref_outside_ascii_is_like_python() {
    strict(NOW);
    let cafe = NOTED.replace("parser.md", "caf\u{e9}.md");
    for (id, projects, file, notes) in [
        (
            "rust29f-projects-ellipsis",
            NOTED,
            "notes/parser.md",
            "see https://example.com/spec\u{2026}\n",
        ),
        (
            "rust29f-projects-percent",
            NOTED,
            "notes/parser.md",
            "https://%s.example.com/api\n",
        ),
        (
            "rust29f-projects-cafe",
            cafe.as_str(),
            "notes/caf\u{e9}.md",
            NOTES,
        ),
    ] {
        let h = unbuilt_project_home(id, projects, NOTES);
        std::fs::write(h.home.join(file), notes).unwrap();
        keep(&h);
        same_turn(&h, id);
    }
}

/// A plugin that only adds redaction terms is served, also when the notes add
/// a link.
#[test]
fn a_notes_link_beside_a_terms_plugin_is_like_python() {
    strict(NOW);
    let id = "rust29f-projects-terms";
    let h = unbuilt_project_home(id, NOTED, NOTES);
    plant(
        &h,
        &[
            (
                "plugins/demo/careerbrew-plugin.yaml",
                "name: demo\nversion: '1'\nsensitive_terms: terms.txt\n",
            ),
            ("plugins/demo/terms.txt", "Cinderholt\n"),
            (
                "plugins.lock.json",
                "{\"plugins\": {\"demo\": {\"name\": \"demo\", \"version\": \"1\", \"origin\": \"plugin:demo\"}}}",
            ),
        ],
    );
    std::fs::write(h.home.join("notes/parser.md"), "https://example.com/spec\n").unwrap();
    keep(&h);
    same_turn(&h, id);
}

/// `feed.mark` takes a mark back while the turn plans: the row is not saved
/// again. The control run proves that the source saves a kept mark.
#[test]
fn a_mark_taken_back_after_the_plan_stays_out_of_evidence() {
    let marked = "{\"at\": \"2026-11-30T08:00:00Z\", \"evidence\": true, \"id\": \"e1\", \"source\": \"github\", \"title\": \"A sample merge\"}\n";
    let personal = "{\"at\": \"2026-11-30T08:00:00Z\", \"evidence\": false, \"id\": \"e1\", \"personal\": true, \"source\": \"github\", \"title\": \"A sample merge\"}\n";
    // The probe reads its home from the environment, so it gets its own run.
    let Ok(taken) = std::env::var("PROBE_TAKES_BACK") else {
        for taken in ["yes", "no"] {
            let home = tempfile::tempdir().unwrap();
            let status = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", std::thread::current().name().unwrap()])
                .env_clear()
                .env("HOME", home.path())
                .env(
                    "CAREERBREW_HOME",
                    careerbrew_vault::test_home::marked(home.path().join("records")),
                )
                .env("CAREERBREW_ENCRYPT", "off")
                .env("CAREERBREW_NOW", "2026-11-30T09:00:00-05:00")
                .env("TZ", "America/Toronto")
                .env("PROBE_TAKES_BACK", taken)
                .status()
                .unwrap();
            assert!(status.success(), "{taken}");
        }
        return;
    };
    let root = std::path::PathBuf::from(std::env::var("CAREERBREW_HOME").unwrap());
    let events = root.join("work/feed/events.jsonl");
    std::fs::create_dir_all(events.parent().unwrap()).unwrap();
    std::fs::create_dir_all(root.join("day")).unwrap();
    std::fs::write(&events, marked).unwrap();
    let new = careerbrew_cli::steps::evidence_source_probe("2026-11-30", &|| {
        if taken == "yes" {
            std::fs::write(&events, personal).unwrap();
        }
    })
    .unwrap();
    let text = |rel: &str| std::fs::read_to_string(root.join(rel)).unwrap_or_default();
    let kept = usize::from(taken == "no");
    assert_eq!(new, kept);
    for rel in ["work/evidence.jsonl", "day/2026-11-30.jsonl"] {
        assert_eq!(text(rel).matches("\"e1\"").count(), kept, "{rel}");
    }
}

/// `careerbrew work note` saves a row while the turn plans. The test holds the
/// evidence lock, so the turn waits at its evidence step, after its plan.
#[test]
fn a_note_saved_after_the_plan_reaches_the_day_log() {
    strict(NOW);
    let marked = "{\"at\": \"2026-11-30T08:00:00Z\", \"evidence\": true, \"id\": \"e1\", \"kind\": \"merge\", \"origin\": \"user\", \"source\": \"github\", \"title\": \"A sample merge\"}\n";
    let note = "{\"at\": \"2026-11-30T08:30:00\", \"id\": \"note:late\", \"impact\": \"\", \"kind\": \"note\", \"origin\": \"user\", \"tags\": [], \"title\": \"A sample late note\"}\n";
    let h = started(Setup {
        id: "rust29f-late-note",
        cli: &[ARGS],
        files: &[PLAIN],
    });
    plant(
        &h,
        &[
            ("work/tasks.yaml", TASKS),
            ("work/feed/events.jsonl", marked),
        ],
    );
    edit_state(&h, |state| {
        state.insert("state".into(), "on".into());
    });
    age_cursors(&h);
    // The first turn keeps the marked event, so the second plans no new row.
    one_turn(&h, &Side::Native);
    let log = h.data.join("day/log-2026-11-30.md");
    assert!(log.exists());
    age_cursors(&h);
    let events = h.data.join("logs/events.jsonl");
    let pulls = || {
        std::fs::read_to_string(&events)
            .unwrap_or_default()
            .matches("work.feed.pull")
            .count()
    };
    let before = pulls();
    let evidence = h.data.join("work/evidence.jsonl");
    let mut cmd = std::process::Command::new(BIN);
    cmd.args(["__day-watch", "--interval=1", "--turns=1"]);
    base(&mut cmd, &h);
    let mut turn = careerbrew_vault::lock::with_lock(&evidence, || {
        let turn = cmd.spawn().unwrap();
        // The feed event is written after the plan, before the evidence step.
        for _ in 0..600 {
            if pulls() > before {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        assert!(pulls() > before, "the turn did not start its cycle");
        let mut rows = std::fs::read_to_string(&evidence).unwrap();
        rows.push_str(note);
        std::fs::write(&evidence, rows).unwrap();
        turn
    })
    .unwrap();
    assert!(turn.wait().unwrap().success());
    let text = std::fs::read_to_string(&log).unwrap();
    assert!(text.contains("A sample late note"), "{text}");
}

/// A feed rule names a place of any type as Python prints it, and a false
/// one reads as empty.
#[test]
fn a_turn_names_odd_feed_places_like_python() {
    strict(NOW);
    let h = started(Setup {
        id: "rust29f-feed-places",
        cli: &[ARGS],
        files: &[PLAIN],
    });
    let places = [
        r#""channel": true"#,
        r#""channel": ["a", 1.5, null]"#,
        r#""channel": {"b": true, "a": 1}"#,
        r#""from": 7"#,
        r#""channel": false, "from": "Sample""#,
        r#""source": true, "channel": "Room""#,
    ];
    let mut events = String::new();
    for (place, extra) in places.iter().enumerate() {
        for row in 0..3 {
            events.push_str(&format!(
                "{{\"id\": \"p{place}-{row}\", \"at\": \"2026-11-29T09:00:00+00:00\", \"ask_mark\": \"not-ask\", {extra}}}\n"
            ));
        }
    }
    // A channel that is a number, on an event with no time.
    events.push_str("{\"id\": \"no-time\", \"ask_mark\": \"not-ask\", \"channel\": 5}\n");
    std::fs::create_dir_all(h.data.join("work/feed")).unwrap();
    std::fs::write(h.data.join("work/feed/events.jsonl"), events).unwrap();
    std::fs::write(h.data.join("work/tasks.yaml"), TASKS).unwrap();
    edit_state(&h, |state| {
        state.insert("state".into(), "on".into());
    });
    age_cursors(&h);
    // With no log for today the turn rebuilds it and the inbox.
    std::fs::remove_file(h.data.join("day/log-2026-11-30.md")).unwrap();
    // Each run restores the home, so save what was planted.
    keep(&h);
    same_turn(&h, "feed places");
    let inbox = std::fs::read_to_string(h.data.join("day/inbox.json")).unwrap();
    for rule in [
        "Treat True messages from #Room as fyi",
        "messages from #True as fyi",
        "messages from #['a', 1.5, None] as fyi",
        "messages from #{'b': True, 'a': 1} as fyi",
        "messages from 7 as fyi",
        "messages from Sample as fyi",
    ] {
        assert!(inbox.contains(rule), "{rule}: {inbox}");
    }
}

/// A project with one source that was never read. It is planted, because
/// `work project add` saves a random id that two recordings cannot share.
const PROJECT: &str = "projects:\n  demo:\n    title: Demo project\n    stale_after_days: 7\n    sources:\n    - kind: doc\n      ref: notes/demo.md\n      checked_at: null\n    tasks: []\n";

/// With `run_pages` off a start writes no page and prints each step, the
/// getting started line, the inbox and the stale sources as text.
#[test]
fn a_start_with_run_pages_off_prints_like_python() {
    strict(NOW);
    let typical = started(Setup {
        id: "rust29f-text-start",
        cli: &[&["init"], &["config", "set", "run_pages", "false"]],
        files: &[PLAIN],
    });
    same(&typical, ARGS, false, "text start");
    let fresh = started(Setup {
        id: "rust29f-text-start-fresh",
        cli: &[&["init"], &["config", "set", "run_pages", "false"]],
        files: &[PLAIN],
    });
    std::fs::remove_file(fresh.data.join("profile.yaml")).unwrap();
    // Each run restores the home, so save the removal.
    keep(&fresh);
    same(&fresh, ARGS, false, "text start with no profile");
    let said = run(&fresh, ARGS, &Side::Native, false).stdout;
    assert!(said.contains("data root: "), "{said}");
    let used = started(Setup {
        id: "rust29f-text-start-used",
        cli: &[&["init"], &["config", "set", "run_pages", "false"]],
        files: &[PLAIN],
    });
    let tasks = used.data.join("work/tasks.yaml");
    std::fs::create_dir_all(tasks.parent().unwrap()).unwrap();
    std::fs::write(tasks, TASKS).unwrap();
    std::fs::write(used.data.join("work/projects.yaml"), PROJECT).unwrap();
    keep(&used);
    same(&used, ARGS, false, "text start in daily use");
    let said = run(&used, ARGS, &Side::Native, false).stdout;
    assert!(said.contains("stale: demo doc notes/demo.md"), "{said}");
}

/// The start that reads no source: only its lists can stop it.
const UNREFRESHED: &[&str] = &["start", "--no-watch", "--no-web", "--no-refresh"];

/// A home with run pages off that holds `text` at `rel`.
fn with_list(id: &'static str, rel: &str, text: &str) -> Home {
    let h = started(Setup {
        id,
        cli: &[&["init"], &["config", "set", "run_pages", "false"]],
        files: &[PLAIN],
    });
    let path = h.data.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
    keep(&h);
    h
}
/// Replay the same failing Python input. The native check must stop before
/// the first preview line or write, including for a row past the preview.
fn check_missing_kind(h: &Home, label: &str, item: usize) -> String {
    let start = oracle::start(h, UNREFRESHED);
    let mut recorded = oracle::answer(
        &format!("refresh/{label}"),
        serde_json::json!([start, false]),
        || {
            let python = run(h, UNREFRESHED, &Side::Python, false);
            serde_json::json!({"python":oracle::result(&python)})
        },
    );
    let python = oracle::observed(recorded["python"].take());
    assert_eq!(python.code, Some(2), "{label}");
    assert_ended_unwritten(h, UNREFRESHED, 1, label);
    let mut cmd = std::process::Command::new(BIN);
    base(&mut cmd, h);
    let result = cmd.args(UNREFRESHED).output().unwrap();
    assert_eq!(result.status.code(), Some(1));
    assert!(result.stdout.is_empty());
    let expected=format!("error: day/inbox.json, item {item}, key kind: kind must be text (fix: restore it from a backup). Nothing was changed.\n");
    assert_eq!(result.stderr, expected.as_bytes());
    python.stdout
}

#[test]
fn a_text_start_checks_every_question_before_printing() {
    strict(NOW);
    let item =
        |id: &str| format!(r#"{{"status":"open","type":"question",{id}"kind":"k","text":"t"}}"#);
    let inbox = |rows: &[String]| format!(r#"{{"items":[{}]}}"#, rows.join(","));
    let good = item(r#""id":"q1","#);
    let no_kind = r#"{"status":"open","type":"question","id":"q9","text":"t"}"#.to_owned();

    let h = with_list(
        "rust29f-text-no-kind",
        "day/inbox.json",
        &inbox(&[good, no_kind.clone()]),
    );
    let said = check_missing_kind(&h, "text start with an item with no kind", 2);
    assert!(said.contains("getting started: "), "{said}");
    assert!(said.contains("question q1"), "{said}");
    assert!(said.ends_with("error: 'kind'\n"), "{said}");

    // Past the five listed rows, Python prints every line and then stops.
    let mut rows: Vec<String> = (0..5).map(|n| item(&format!(r#""id":"q{n}","#))).collect();
    rows.push(no_kind);
    let h = with_list("rust29f-text-sixth", "day/inbox.json", &inbox(&rows));
    std::fs::write(h.data.join("work/projects.yaml"), PROJECT).unwrap();
    keep(&h);
    let said = check_missing_kind(&h, "text start with a sixth item with no kind", 6);
    assert!(said.contains("stale: demo doc notes/demo.md"), "{said}");
    assert!(said.contains("change a default: "), "{said}");
    assert!(said.ends_with("error: 'kind'\n"), "{said}");
}

#[test]
fn a_text_start_stops_before_the_checklist_on_a_broken_watcher_state() {
    strict(NOW);
    for (id, text) in [
        ("rust29f-text-watch-json", "{"),
        ("rust29f-text-watch-list", "[1]"),
    ] {
        let h = with_list(id, "day/watch.json", text);
        let got = observe(&h, UNREFRESHED, &Side::Native);
        assert_eq!(got.code, Some(1), "{got:?}");
        assert!(got.stdout.is_empty());
        assert!(got.events.is_empty());
    }
}

/// A promise that is still open and past its day, as `work promise add` saves
/// it.
const PROMISED: &str = "projects:\n  promise-0a1b2c3d:\n    incarnation_id: eb0545af2e5943528118c819014d6c69\n    created_at: '2026-11-28T15:00:00+00:00'\n    memory: ''\n    stale_after_days: 7\n    sources: []\n    tasks: []\n    kind: promise\n    title: Send the sample notes\n    promise:\n      event: ''\n      to: Sam\n      due: '2026-11-28'\n      made_at: '2026-11-28T10:00:00-05:00'\n      steps: {}\n";

/// A text start counts the open promises before the getting started line.
#[test]
fn a_text_start_names_your_open_promises_like_python() {
    strict(NOW);
    let h = started(Setup {
        id: "rust29f-text-start-promise",
        cli: &[&["init"], &["config", "set", "run_pages", "false"]],
        files: &[PLAIN],
    });
    std::fs::create_dir_all(h.data.join("work")).unwrap();
    std::fs::write(h.data.join("work/projects.yaml"), PROMISED).unwrap();
    keep(&h);
    same(&h, ARGS, false, "text start with a promise");
    let said = run(&h, ARGS, &Side::Native, false).stdout;
    let line = "promises you made: 1 open, 1 overdue (careerbrew work promise list)";
    assert!(said.contains(line), "{said}");
}

/// A sensitive term (here the employer's name) that occurs in a line is
/// redacted, as Python's `say` does it.
#[test]
fn a_text_start_redacts_each_line_like_python() {
    strict(NOW);
    let h = started(Setup {
        id: "rust29f-text-start-term",
        cli: &[
            &["init"],
            &["config", "set", "run_pages", "false"],
            &[
                "data",
                "set",
                "profile.yaml",
                "--employer",
                "change a default",
            ],
        ],
        files: &[PLAIN],
    });
    same(&h, ARGS, false, "text start with a sensitive term");
    let said = run(&h, ARGS, &Side::Native, false).stdout;
    assert!(said.contains("[REDACTED]: careerbrew config set"), "{said}");
    assert!(!said.contains("change a default"), "{said}");
}

/// A start in daily use with no pinned clock: the read before the writes
/// leaves no pin that the research step refuses.
#[test]
fn a_start_in_daily_use_with_no_clock_pin_finishes() {
    strict(NOW);
    let h = started(Setup {
        id: "rust29f-unpinned-start",
        cli: &[&["init"]],
        files: &[PLAIN],
    });
    std::fs::create_dir_all(h.data.join("work")).unwrap();
    std::fs::write(h.data.join("work/projects.yaml"), PROJECT).unwrap();
    let mut cmd = std::process::Command::new(env!("CARGO_BIN_EXE_careerbrew-native"));
    cmd.args(ARGS);
    base(&mut cmd, &h);
    let done = cmd.env_remove("CAREERBREW_NOW").output().unwrap();
    let said = String::from_utf8_lossy(&done.stderr);
    assert_eq!(done.status.code(), Some(0), "{said}");
}

/// A home with no tasks, goals, projects or results still keeps the marked
/// events of its feed: the turn saves them as Python does.
#[test]
fn a_turn_with_no_work_keeps_a_marked_event_like_python() {
    strict(NOW);
    let event = |at: &str, marked: bool| {
        format!("{{\"at\": \"{at}\", \"evidence\": {marked}, \"id\": \"e1\", \"kind\": \"review\", \"origin\": \"user\", \"source\": \"github\", \"tags\": [\"ownership\"], \"title\": \"Resolved a sample incident\", \"url\": \"https://example.invalid/e1\"}}\n")
    };
    for (id, events, saved, today) in [
        (
            "rust29f-nowork-marked",
            event("2026-11-30T08:20:00Z", true),
            true,
            true,
        ),
        (
            "rust29f-nowork-older",
            event("2026-11-20T08:20:00Z", true),
            true,
            false,
        ),
        (
            "rust29f-nowork-unmarked",
            event("2026-11-30T08:20:00Z", false),
            false,
            false,
        ),
    ] {
        let h = started(Setup {
            id,
            cli: &[ARGS],
            files: &[PLAIN],
        });
        assert!(!h.data.join("work/tasks.yaml").exists(), "{id}");
        plant(&h, &[("work/feed/events.jsonl", events.as_str())]);
        edit_state(&h, |state| {
            state.insert("state".into(), "on".into());
        });
        let _ = std::fs::remove_file(h.data.join("day/log-2026-11-30.md"));
        age_cursors(&h);
        same_turn(&h, id);
        let read = |rel: &str| std::fs::read_to_string(h.data.join(rel)).unwrap_or_default();
        let title = "Resolved a sample incident";
        assert_eq!(read("work/evidence.jsonl").contains(title), saved, "{id}");
        assert_eq!(read("day/2026-11-30.jsonl").contains(title), today, "{id}");
    }
}

/// A home with no work whose only kept record is the evidence file takes the
/// work turn too, and today's row joins today's results.
#[test]
fn a_turn_with_no_work_reads_kept_evidence_alone_like_python() {
    strict(NOW);
    let h = started(Setup {
        id: "rust29f-nowork-evidence",
        cli: &[ARGS],
        files: &[PLAIN],
    });
    assert!(!h.data.join("work/feed/events.jsonl").exists());
    plant(&h, &[("work/evidence.jsonl", KEPT_ALONE)]);
    edit_state(&h, |state| {
        state.insert("state".into(), "on".into());
    });
    let _ = std::fs::remove_file(h.data.join("day/log-2026-11-30.md"));
    age_cursors(&h);
    same_turn(&h, "kept evidence alone");
    let rows = std::fs::read_to_string(h.data.join("day/2026-11-30.jsonl")).unwrap();
    assert!(rows.contains("Resolved a sample incident"), "{rows}");
}

const KEPT_ALONE: &str = r#"{"at": "2026-11-30T08:20:00Z", "id": "e1", "kind": "review", "origin": "user", "source": "github", "tags": ["ownership"], "title": "Resolved a sample incident", "url": "https://example.invalid/e1"}
"#;

/// A home with no work that has today's log but no saved plan: the turn
/// builds the plan, also where the watcher already announced today's.
#[test]
fn a_turn_beside_a_log_with_no_plan_matches_python() {
    strict(NOW);
    for (id, said) in [("rust29f-no-plan", false), ("rust29f-no-plan-said", true)] {
        let h = started(Setup {
            id,
            cli: &[ARGS],
            files: &[PLAIN],
        });
        edit_state(&h, |state| {
            state.insert("state".into(), "on".into());
            if said {
                state.insert("last_plan_day".into(), "2026-11-30".into());
            }
        });
        let plan = h.data.join("day/plan-2026-11-30.json");
        std::fs::remove_file(&plan).unwrap();
        assert!(h.data.join("day/log-2026-11-30.md").is_file(), "{id}");
        age_cursors(&h);
        same_turn(&h, id);
        // The next step keeps a plan too, so both homes end with one.
        assert!(plan.is_file(), "{id}");
    }
}

/// With pop-ups on, the turn and the start tell about a new event
/// themselves, as `notify.run` does.
#[test]
fn a_new_event_pops_up_like_python() {
    strict(NOW);
    let page = "{\"at\": \"2026-11-30T08:40:00Z\", \"id\": \"pd:1\", \"kind\": \"page\", \"origin\": \"user\", \"source\": \"pagerduty\", \"title\": \"Sample outage page\", \"triage\": \"act\", \"url\": \"https://example.invalid/incidents/1\"}\n";
    let stored = "{\"items\": [], \"popups\": []}";
    let work: &[(&str, &str)] = &[("work/tasks.yaml", TASKS), ("work/feed/events.jsonl", page)];
    for (id, files, shows, start) in [
        ("rust29f-pop-up", work, true, false),
        ("rust29f-pop-up-start", work, true, true),
        ("rust29f-pop-up-idle", &[][..], false, false),
        (
            "rust29f-pop-up-stored",
            &[("day/notifications.json", stored)][..],
            false,
            false,
        ),
    ] {
        let mut h = home(
            Setup {
                id,
                cli: &[ARGS],
                files: &[PLAIN],
            },
            true,
        );
        native_checkout(&mut h);
        fake_tools(
            &mut h,
            &[(
                "terminal-notifier",
                "echo shown >> \"$HOME/osascript-argv.txt\"",
            )],
        );
        // A start takes the example's settings and this one key.
        let settings = std::fs::read_to_string(h.data.join("settings.yaml")).unwrap();
        let settings = format!("{settings}\nnotify_events: true\n");
        plant(&h, &[("settings.yaml", &settings)]);
        plant(&h, files);
        edit_state(&h, |state| {
            state.insert("state".into(), "on".into());
        });
        age_cursors(&h);
        if start {
            same(&h, ARGS, false, id);
        } else {
            same_turn(&h, id);
        }
        let saved = std::fs::read_to_string(h.data.join("day/notifications.json")).unwrap();
        assert_eq!(saved.contains("\"sent\""), shows, "{id}: {saved}");
        let events = std::fs::read_to_string(h.data.join("logs/events.jsonl")).unwrap();
        let sent = format!("\"sent\": {}", u8::from(shows));
        assert!(
            events
                .lines()
                .any(|row| row.contains("notify.check") && row.contains(&sent)),
            "{id}: {events}"
        );
    }
}

/// One more act-now page in the feed: `n` names it.
fn page(n: u8) -> String {
    format!("{{\"at\": \"2026-11-30T08:4{n}:00Z\", \"id\": \"pd:{n}\", \"kind\": \"page\", \"origin\": \"user\", \"source\": \"pagerduty\", \"title\": \"Sample outage page {n}\", \"triage\": \"act\", \"url\": \"https://example.invalid/incidents/{n}\"}}\n")
}

/// A home whose watcher turn pops up the feed's pages through a fake
/// notifier. It writes the title, subtitle, message and group it got to the
/// receipt, then does `ends`. The click command differs between the sides.
fn pop_up_home(id: &'static str, settings: &str, feed: &str, ends: &str) -> Home {
    let mut h = home(
        Setup {
            id,
            cli: &[ARGS],
            files: &[PLAIN],
        },
        true,
    );
    native_checkout(&mut h);
    let body = format!(
        "printf '%s\\n' \"$2\" \"$4\" \"$6\" \"$8\" >> \"$HOME/osascript-argv.txt\"\n{ends}"
    );
    fake_tools(&mut h, &[("terminal-notifier", &body)]);
    let example = std::fs::read_to_string(h.data.join("settings.yaml")).unwrap();
    let settings = format!("{example}\nnotify_events: true\n{settings}");
    plant(
        &h,
        &[
            ("settings.yaml", &settings),
            ("work/tasks.yaml", TASKS),
            ("work/feed/events.jsonl", feed),
        ],
    );
    edit_state(&h, |state| {
        state.insert("state".into(), "on".into());
    });
    age_cursors(&h);
    h
}

/// What the fake notifier got, one argument a line. Empty: it never ran.
fn received(h: &Home) -> String {
    std::fs::read_to_string(h.home.join("osascript-argv.txt")).unwrap_or_default()
}

/// The turn's `notify.check` and `notify.error` rows of the event log.
fn notify_rows(h: &Home) -> String {
    let events = std::fs::read_to_string(h.data.join("logs/events.jsonl")).unwrap();
    events
        .lines()
        .filter(|row| row.contains("notify.check") || row.contains("notify.error"))
        .map(|row| format!("{row}\n"))
        .collect()
}

/// A notifier that started has sent the pop-up, whatever it exits with and
/// however long it takes. A private term never reaches it.
#[test]
fn a_pop_up_is_delivered_like_python() {
    strict(NOW);
    let both = format!("{}{}", page(1), page(2));
    let one = page(1);
    for (id, settings, feed, ends, extra, sent, got, error) in [
        (
            "rust29f-pop-up-exit",
            "",
            &one,
            "exit 1",
            None,
            1,
            "PagerDuty",
            "",
        ),
        (
            "rust29f-pop-up-slow",
            "",
            &one,
            // The replay PATH holds no `sleep`.
            "exec /bin/sleep 30",
            None,
            1,
            "PagerDuty",
            // The event log lowercases each value, as Python's does.
            "timeoutexpired",
        ),
        (
            "rust29f-pop-up-term",
            "",
            &one,
            "exit 0",
            Some("PagerDuty\n"),
            1,
            "[REDACTED]",
            "",
        ),
        (
            "rust29f-pop-up-two",
            "",
            &both,
            "exit 0",
            None,
            1,
            "2 new for you",
            "",
        ),
        (
            "rust29f-pop-up-quiet",
            "notify_quiet_hours: \"00:00-23:59\"\n",
            &one,
            "exit 0",
            None,
            0,
            "",
            "",
        ),
        (
            "rust29f-pop-up-cap",
            "notify_daily_cap: 0\n",
            &one,
            "exit 0",
            None,
            0,
            "",
            "",
        ),
    ] {
        let h = pop_up_home(id, settings, feed, ends);
        if let Some(terms) = extra {
            plant(&h, &[("sensitive-terms.txt", terms)]);
            keep(&h);
        }
        same_turn(&h, id);
        let rows = notify_rows(&h);
        assert!(rows.contains(&format!("\"sent\": {sent}")), "{id}: {rows}");
        assert_eq!(
            rows.contains("notify.error"),
            !error.is_empty(),
            "{id}: {rows}"
        );
        assert!(rows.contains(error), "{id}: {rows}");
        let args = received(&h);
        assert_eq!(args.is_empty(), got.is_empty(), "{id}: {args}");
        assert!(args.contains(got), "{id}: {args}");
        if extra.is_some() {
            assert!(!args.contains("PagerDuty"), "{id}: {args}");
        }
    }
}

/// The turn after a pop-up shows nothing again. A new page inside the batch
/// time is held; with no batch time it pops up on its own.
#[test]
fn a_second_turn_after_a_pop_up_is_like_python() {
    strict(NOW);
    for (id, again, settings, second_pops) in [
        (
            "rust29f-pop-up-held",
            "rust29f-pop-up-held-again",
            "",
            false,
        ),
        (
            "rust29f-pop-up-next",
            "rust29f-pop-up-next-again",
            "notify_batch_minutes: 0\n",
            true,
        ),
    ] {
        let h = pop_up_home(id, settings, &page(1), "exit 0");
        same_turn(&h, id);
        let first = received(&h);
        assert!(!first.is_empty(), "{id}");
        // The log holds process times, which no recorded start repeats.
        std::fs::remove_file(h.data.join("logs/events.jsonl")).unwrap();
        plant(
            &h,
            &[("work/feed/events.jsonl", &format!("{}{}", page(1), page(2)))],
        );
        // The first turn left the process of its run, which differs each time.
        edit_state(&h, |state| {
            for name in ["code_stamp", "pid", "started_at"] {
                state.remove(name);
            }
        });
        for lock in ["day/watch.lock", "day/watch.loop.lock"] {
            let _ = std::fs::remove_file(h.data.join(lock));
        }
        age_cursors(&h);
        keep(&h);
        same_turn(&h, again);
        let rows = notify_rows(&h);
        let sent = format!("\"sent\": {}", u8::from(second_pops));
        assert!(rows.contains(&sent), "{again}: {rows}");
        assert_eq!(received(&h).len() > first.len(), second_pops, "{again}");
    }
}

const CONNECTOR: &str = "connectors:\n- kind: github\n  user: sample\n  token: env:CB_SYNTH_ITEM\n";
const FOUND: &str = "{\"items\": [{\"id\": 7, \"title\": \"Sample connector change\", \"state\": \"closed\", \"draft\": false, \"created_at\": \"2026-11-30T08:00:00Z\", \"html_url\": \"https://example.invalid/pr/7\", \"pull_request\": {\"merged_at\": \"2026-11-30T08:30:00Z\"}}]}";
/// The value of the planted secret: no file or event of a turn may hold it.
const CANARY: &str = concat!("cb-canary", "-7q");

/// A work home with one `github` connector, saved for `restore`.
fn connected(id: &'static str, connectors: &str) -> Home {
    let mut h = started(Setup {
        id,
        cli: &[ARGS],
        files: &[PLAIN],
    });
    with_env(&mut h, "CB_SYNTH_ITEM", CANARY);
    plant(
        &h,
        &[
            ("work/tasks.yaml", TASKS),
            ("work/connectors.yaml", connectors),
        ],
    );
    edit_state(&h, |state| {
        state.insert("state".into(), "on".into());
    });
    h
}

/// Recorded replies: every GitHub search answers `answer`.
fn replies(h: &mut Home, answer: &str) {
    let folder = h.home.join("replies");
    std::fs::create_dir_all(folder.join("api.github.com")).unwrap();
    std::fs::write(folder.join("api.github.com/search_issues.json"), answer).unwrap();
    with_env(h, "CAREERBREW_HTTP_FIXTURES", folder.to_str().unwrap());
}

/// The turn's answer matches Python's, `row` is in the events, the pull
/// request is saved only for a good reply, and the secret is nowhere.
fn connector_turn(h: &Home, label: &str, row: &str, found: bool) {
    saved_turn(h, label, row, "Sample connector change", found);
}

/// `connector_turn` for the evidence row that holds `title`.
fn saved_turn(h: &Home, label: &str, row: &str, title: &str, found: bool) {
    keep(h);
    same_turn(h, label);
    assert_connector_saved(h, label, row, title, found);
}

fn assert_connector_saved(h: &Home, label: &str, row: &str, title: &str, found: bool) {
    let read = |rel: &str| std::fs::read_to_string(h.data.join(rel)).unwrap_or_default();
    let events = read("logs/events.jsonl");
    let saved = read("work/evidence.jsonl");
    assert!(events.contains(row), "{label}: {events}");
    assert_eq!(saved.contains(title), found, "{label}: {saved}");
    assert!(
        !events.contains(CANARY) && !saved.contains(CANARY),
        "{label}"
    );
}

/// A configured connector runs in the watcher turn: beside a saved log or
/// none, with a good reply, an expired sign-in, a reply that is no JSON, and
/// inside the refresh window of the other sources.
#[test]
fn a_work_turn_runs_a_configured_connector_like_python() {
    strict(NOW);
    for (id, answer, row, log, aged) in [
        (
            "rust29f-connector-new-day",
            FOUND,
            "connector.run",
            false,
            true,
        ),
        (
            "rust29f-connector-window",
            FOUND,
            "connector.run",
            true,
            false,
        ),
        (
            "rust29f-connector-expired",
            "{\"__status\": 401}",
            "work.collect.error",
            true,
            true,
        ),
        (
            "rust29f-connector-bad-reply",
            "not a reply",
            "work.collect.error",
            true,
            true,
        ),
    ] {
        let mut h = connected(id, CONNECTOR);
        replies(&mut h, answer);
        if !log {
            let _ = std::fs::remove_file(h.data.join("day/log-2026-11-30.md"));
        }
        if aged {
            age_cursors(&h);
        }
        connector_turn(&h, id, row, answer == FOUND);
    }
}

/// A git log that is not UTF-8 fails its source in a turn with a connector,
/// as Python's decode does, and the connector still runs.
#[test]
fn a_work_turn_with_a_connector_and_a_bad_git_log_is_like_python() {
    strict(NOW);
    let mut h = connected("rust29f-connector-git-bytes", CONNECTOR);
    replies(&mut h, FOUND);
    plant(&h, &[("work/sources.yaml", GIT_SOURCE)]);
    git_home(&h);
    fake_tools(
        &mut h,
        &[(
            "git",
            "case \"$*\" in *--no-merges*) printf 'caf\\351\\n';; *) PATH=/usr/bin:/bin exec git \"$@\";; esac",
        )],
    );
    age_cursors(&h);
    connector_turn(
        &h,
        "rust29f-connector-git-bytes",
        "work.collect.error",
        true,
    );
}

/// A pull request a connector finds moves from draft to open to merged, and
/// each turn saves the new state.
#[test]
fn a_work_turn_follows_a_pull_request_from_a_github_connector_like_python() {
    strict(NOW);
    let mut h = connected("rust29f-connector-states", CONNECTOR);
    for (step, state, draft, merged, fact) in [
        ("draft", "open", true, "null", r#""draft": true"#),
        ("open", "open", false, "null", r#""draft": false"#),
        (
            "merged",
            "closed",
            false,
            "\"2026-11-30T08:30:00Z\"",
            r#""merged_at": "2026-11-30T08:30:00Z""#,
        ),
    ] {
        let found = FOUND
            .replace("\"closed\"", &format!("\"{state}\""))
            .replace("\"draft\": false", &format!("\"draft\": {draft}"))
            .replace("\"2026-11-30T08:30:00Z\"}", &format!("{merged}}}"));
        replies(&mut h, &found);
        age_cursors(&h);
        connector_turn(
            &h,
            &format!("rust29f-connector-{step}"),
            "connector.run",
            true,
        );
        let rows = std::fs::read_to_string(h.data.join("day/2026-11-30.jsonl")).unwrap();
        assert!(rows.contains(fact), "{step}: {rows}");
        // The loop's pid, start time and lock differ on every run.
        edit_state(&h, |state| {
            for name in ["code_stamp", "pid", "started_at"] {
                state.remove(name);
            }
        });
        std::fs::remove_file(h.data.join("day/watch.loop.lock")).unwrap();
    }
}

// The connector recordings include the port, so we cannot choose another one.
const CONNECTOR_BIND_LIMIT: Duration = Duration::from_secs(30);

fn bind_connector(port: u16, limit: Duration) -> Result<TcpListener, String> {
    let start = std::time::Instant::now();
    loop {
        match TcpListener::bind(("127.0.0.1", port)) {
            Ok(listener) => return Ok(listener),
            Err(error) if error.kind() == std::io::ErrorKind::AddrInUse => {
                let remaining = limit.saturating_sub(start.elapsed());
                if remaining.is_zero() {
                    return Err(format!(
                        "connector port {port} still in use after {limit:?}"
                    ));
                }
                std::thread::sleep(remaining.min(Duration::from_millis(50)));
            }
            Err(error) => return Err(format!("cannot bind connector port {port}: {error}")),
        }
    }
}

#[test]
fn a_connector_waits_for_a_busy_port_to_be_released() {
    let held = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = held.local_addr().unwrap().port();
    let holder = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(100));
        drop(held);
    });
    let listener = bind_connector(port, CONNECTOR_BIND_LIMIT).unwrap();
    holder.join().unwrap();
    assert_eq!(listener.local_addr().unwrap().port(), port);
}

#[test]
fn a_connector_timeout_names_the_busy_port() {
    let held = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = held.local_addr().unwrap().port();
    let limit = Duration::from_millis(20);
    let start = std::time::Instant::now();
    let error = bind_connector(port, limit).unwrap_err();
    assert!(start.elapsed() >= limit);
    assert!(error.contains(&format!("port {port} ")), "{error}");
}

/// A loopback server: it answers each request with `body`, or never.
fn serve(port: u16, body: Option<&'static str>) {
    let listener = bind_connector(port, CONNECTOR_BIND_LIMIT).unwrap();
    serve_on(listener, move |_| body.map(ok));
}

fn ok(body: &str) -> String {
    format!(
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
}

/// Answers each request that carries the token by its lowercased head. No
/// answer holds the request.
fn serve_on(
    listener: std::net::TcpListener,
    reply: impl Fn(&str) -> Option<String> + Send + 'static,
) {
    use std::io::{Read, Write};
    std::thread::spawn(move || {
        let mut held = Vec::new();
        for mut stream in listener.incoming().flatten() {
            let mut request = [0; 4096];
            let read = stream.read(&mut request).unwrap_or(0);
            // No token, no answer: a turn that sends none fails its test.
            let head = String::from_utf8_lossy(&request[..read]).to_ascii_lowercase();
            if !head.contains(&format!("authorization: bearer {CANARY}")) {
                let _ = stream.write_all(
                    b"HTTP/1.1 401 Unauthorized\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                );
                continue;
            }
            let Some(answer) = reply(&head) else {
                held.push(stream);
                continue;
            };
            let _ = stream.write_all(answer.as_bytes());
        }
    });
}

/// The same turn with real requests: a good reply, and one past the time
/// limit. The ports are fixed, as the address is part of the recorded home.
#[test]
fn a_work_turn_reads_a_live_connector_like_python() {
    strict(NOW);
    for (id, port, body, row) in [
        (
            "rust29f-connector-live",
            47_613,
            Some(FOUND),
            "connector.run",
        ),
        ("rust29f-connector-slow", 47_614, None, "work.collect.error"),
        (
            "rust29f-connector-mark",
            47_615,
            Some(concat!("\u{feff}", r#"{"items": []}"#)),
            "connector.run",
        ),
    ] {
        serve(port, body);
        let h = connected(id, &format!("{CONNECTOR}  api: http://127.0.0.1:{port}\n"));
        age_cursors(&h);
        connector_turn(&h, id, row, body == Some(FOUND));
    }
}

/// A start with a refresh reads the connector too.
#[test]
fn a_start_runs_a_configured_connector_like_python() {
    strict(NOW);
    let id = "rust29f-connector-start";
    let mut h = connected(id, CONNECTOR);
    replies(&mut h, FOUND);
    age_cursors(&h);
    keep(&h);
    same(&h, ARGS, false, id);
    let saved = std::fs::read_to_string(h.data.join("work/evidence.jsonl")).unwrap();
    assert!(saved.contains("Sample connector change"), "{saved}");
}

const HANDOFF: (&str, &str) = (
    "day/handoff-2026-11-27.json",
    "{\"day\": \"2026-11-27\", \"items\": [{\"id\": \"h-1\", \"section\": \"waiting\", \"text\": \"Synthetic review\"}, {\"id\": \"h-2\", \"section\": \"gotchas\", \"text\": \"Synthetic gotcha\"}]}",
);
const OVERDUE_TASKS: (&str, &str) = (
    "work/tasks.yaml",
    "tasks:\n- id: t1\n  title: Ship the parser cleanup\n  status: open\n  due: '2026-11-27'\n  estimate_h: 2\n  source: user\n- id: t2\n  title: Synthetic follow-up\n  status: open\n  source: user\n",
);
const LINE_TERMS: (&str, &str) = ("profile.yaml", "sensitive: [default, verify]\n");
const CHECKLIST_TERM: (&str, &str) = ("profile.yaml", "sensitive: [checklist]\n");
const NO_PAGES: &[&[&str]] = &[&["init"], &["config", "set", "run_pages", "false"]];

/// A profile term that only the printed step lines hold is redacted.
#[test]
fn a_start_with_run_pages_off_redacts_its_lines_like_python() {
    strict(NOW);
    for (id, files) in [
        (
            "rust29f-pages-off-terms",
            &[PLAIN, OVERDUE_TASKS, HANDOFF, LINE_TERMS][..],
        ),
        // A home with no work takes the other native path.
        ("rust29f-pages-off-checklist", &[PLAIN, CHECKLIST_TERM][..]),
    ] {
        let h = started(Setup {
            id,
            cli: NO_PAGES,
            files,
        });
        same(&h, ARGS, false, id);
    }
}

/// Two `github` connectors of your own run in one turn.
#[test]
fn a_work_turn_runs_two_connectors_like_python() {
    strict(NOW);
    let id = "rust29f-connector-two";
    let mut h = connected(
        id,
        &format!("{CONNECTOR}- kind: github\n  user: other\n  token: env:CB_SYNTH_ITEM\n"),
    );
    replies(&mut h, FOUND);
    age_cursors(&h);
    connector_turn(&h, id, "connector.run", true);
}

/// A watcher that hands over runs one Python process for the turn. This one
/// stops the watcher, so the native side fails and does not loop.
fn no_hand_over(h: &mut Home) {
    use std::os::unix::fs::PermissionsExt;
    let script = h.home.join("stop-watcher.sh");
    std::fs::write(&script, "#!/bin/sh\nkill $PPID\n").unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    with_env(h, "CAREERBREW_NATIVE_PYTHON", script.to_str().unwrap());
}

const DEMO_PLUGIN: [(&str, &str); 3] = [
    (
        "plugins.lock.json",
        r#"{"plugins":{"demo":{"name":"demo","version":"1","origin":"plugin:demo"}}}"#,
    ),
    (
        "plugins/demo/careerbrew-plugin.yaml",
        "name: demo\nversion: '1'\nprovides:\n  evidence_sources: evidence.yaml\n",
    ),
    ("plugins/demo/evidence.yaml", CONNECTOR),
];

/// A plugin's `github` connector runs in a turn and in `work collect`, and
/// its rows keep the plugin's origin (#2526).
#[test]
fn a_plugin_connector_keeps_its_origin_like_python() {
    strict(NOW);
    for id in [
        "rust29f-connector-plugin",
        "rust29f-connector-plugin-collect",
    ] {
        let mut h = connected(id, "connectors: []\n");
        no_hand_over(&mut h);
        plant(&h, &DEMO_PLUGIN);
        replies(&mut h, FOUND);
        // No cursor is aged: the plugin itself is not a change to note yet.
        if id.ends_with("-collect") {
            // These hold the wall-clock time, which this comparison does not
            // mask, and `work collect` does not read them.
            for name in ["day/cursors.json", "day/watch.json"] {
                std::fs::remove_file(h.data.join(name)).unwrap();
            }
            keep(&h);
            oracle::assert_same(&h, &["work", "collect"], false, id);
        } else {
            connector_turn(&h, id, "connector.run", true);
        }
        let saved = std::fs::read_to_string(h.data.join("work/evidence.jsonl")).unwrap();
        assert!(saved.contains("plugin:demo"), "{id}: {saved}");
    }
}

/// Company pivots must leave the connector result intact (#2430).
#[test]
fn a_company_change_beside_a_connector_marks_prep_stale() {
    strict(NOW);
    let day = "day/2026-11-30.jsonl";
    let events = "changes/events.jsonl";
    let stale = "prep/stale.json";
    // The recording has whole-file hashes. Replay the same connector without
    // the company changes to get the exact bytes Python expects to remain.
    let control_id = "rust29f-connector";
    let mut control = connected(control_id, CONNECTOR);
    replies(&mut control, FOUND);
    age_cursors(&control);
    connector_turn(&control, control_id, "connector.run", true);
    let expected = std::fs::read_to_string(control.data.join(day)).unwrap();
    assert!(expected.contains("Sample connector change"));
    assert!(!control.data.join(events).exists());
    assert!(!control.data.join(stale).exists());

    let id = "rust29f-connector-change";
    let mut h = connected(id, CONNECTOR);
    replies(&mut h, FOUND);
    edit_snapshot(&h, move_companies);
    age_cursors(&h);
    keep(&h);
    same_turn_except(&h, id, &[day, events, stale]);
    assert_connector_saved(&h, id, "changes.pivot", "Sample connector change", true);

    let marks = prep_marks(&h);
    let marks = marks.as_object().unwrap();
    assert_eq!(marks.len(), 2);
    for reason in ["company changed", "company added"] {
        assert!(marks.values().any(|mark| mark["reason"] == reason));
    }
    let log = std::fs::read_to_string(h.data.join(events)).unwrap();
    let changes: Vec<serde_json::Value> = log
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(changes.len(), 3);
    let daily = std::fs::read_to_string(h.data.join(day)).unwrap();
    let mut remaining: Vec<_> = daily.split_inclusive('\n').collect();
    for change in ["added", "changed", "removed"] {
        let row = changes
            .iter()
            .find(|row| row["kind"] == "company" && row["change"] == change)
            .unwrap();
        let company = row["id"].as_str().unwrap();
        let title = format!(
            "{change} company {company}: {}",
            row["action"].as_str().unwrap()
        );
        let index = remaining
            .iter()
            .position(|line| {
                let result: serde_json::Value = serde_json::from_str(line).unwrap();
                result["kind"] == "pivot"
                    && result["source"] == "changes"
                    && result["title"] == title
            })
            .expect("missing company pivot in the daily results");
        remaining.remove(index);
    }
    assert_eq!(remaining.concat(), expected);
}

const JIRA: &str = "connectors:\n- kind: jira\n  base_url: https://jira.example.invalid\n  token: env:CB_SYNTH_ITEM\n";
const JIRA_TICKETS: &str = r#"{"issues": [{"key": "SYN-1", "fields": {"summary": "Synthetic ticket", "issuetype": {"name": "Bug"}, "resolutiondate": "2026-11-30T08:00:00.000+0000"}}]}"#;

const JIRA_ASSIGNED: &str =
    r#"{"issues": [{"key": "SYN-2", "fields": {"summary": "Synthetic assigned ticket"}}]}"#;
const JIRA_NO_KEY: &str = r#"{"issues": [{"fields": {"summary": "Synthetic ticket"}}]}"#;

/// An assigned ticket whose fields are text, and an open proposal that a
/// rebuild without it would drop.
const JIRA_BROKEN_FIELDS: &str = r#"{"issues": [{"key": "SYN-3", "fields": "broken"}]}"#;
const OPEN_PROPOSAL: &str = r#"{"items": [{"id": "synthetic-open", "type": "proposal", "kind": "task-done", "text": "Synthetic open proposal", "why": "synthetic", "data": {}, "status": "open", "created_at": "2026-11-30T08:00:00"}]}"#;

/// Recorded Jira replies: the token check and the search, which serves both
/// the evidence and the assigned tickets.
fn jira_replies(h: &mut Home, myself: &str, search: &str) {
    let folder = h.home.join("replies");
    let host = folder.join("jira.example.invalid");
    std::fs::create_dir_all(&host).unwrap();
    std::fs::write(host.join("rest_api_3_myself.json"), myself).unwrap();
    std::fs::write(host.join("rest_api_3_search_jql.json"), search).unwrap();
    with_env(h, "CAREERBREW_HTTP_FIXTURES", folder.to_str().unwrap());
}

/// The inbox proposes a task for the assigned ticket, or does not.
fn assert_ticket(h: &Home, label: &str, proposed: bool) {
    let inbox = std::fs::read_to_string(h.data.join("day/inbox.json")).unwrap_or_default();
    assert_eq!(
        inbox.contains("Add a task for SYN-1"),
        proposed,
        "{label}: {inbox}"
    );
    assert!(!inbox.contains(CANARY), "{label}");
}

/// A `jira` connector runs in the watcher turn: its done issues become
/// evidence, and the inbox rebuild asks for the assigned tickets.
#[test]
fn a_work_turn_runs_a_jira_connector_like_python() {
    strict(NOW);
    let expired = "{\"__status\": 401}";
    for (id, myself, search, row, found) in [
        (
            "rust29f-connector-jira",
            "{}",
            JIRA_TICKETS,
            "connector.run",
            true,
        ),
        (
            "rust29f-connector-jira-expired",
            expired,
            expired,
            "work.collect.error",
            false,
        ),
        (
            "rust29f-connector-jira-bad-reply",
            "{}",
            "not a reply",
            "work.collect.error",
            false,
        ),
    ] {
        let mut h = connected(id, JIRA);
        no_hand_over(&mut h);
        jira_replies(&mut h, myself, search);
        age_cursors(&h);
        saved_turn(&h, id, row, "SYN-1: Synthetic ticket", found);
        assert_ticket(&h, id, found);
    }
}

/// The same turn with real requests, and a start with a refresh.
#[test]
fn a_jira_connector_is_read_live_and_in_a_start_like_python() {
    strict(NOW);
    for (id, port, assigned, row) in [
        (
            "rust29f-connector-jira-live",
            47_616,
            Some(JIRA_ASSIGNED),
            "connector.run",
        ),
        (
            "rust29f-connector-jira-live-no-key",
            47_618,
            Some(JIRA_NO_KEY),
            "day.source.error",
        ),
        (
            "rust29f-connector-jira-live-broken-fields",
            47_619,
            Some(JIRA_BROKEN_FIELDS),
            "day.source.error",
        ),
        (
            "rust29f-connector-jira-slow",
            47_617,
            None,
            "work.collect.error",
        ),
    ] {
        // The token check, the assigned tickets and the done issues each have
        // their own answer.
        let listener = bind_connector(port, CONNECTOR_BIND_LIMIT).unwrap();
        serve_on(listener, move |head| {
            let assigned = assigned?;
            Some(ok(if head.contains("/myself") {
                "{}"
            } else if head.contains("!=") || head.contains("%21%3d") {
                assigned
            } else {
                JIRA_TICKETS
            }))
        });
        let mut h = connected(
            id,
            &JIRA.replace(
                "https://jira.example.invalid",
                &format!("http://127.0.0.1:{port}"),
            ),
        );
        no_hand_over(&mut h);
        age_cursors(&h);
        let broken = assigned == Some(JIRA_BROKEN_FIELDS);
        if broken {
            plant(&h, &[("day/inbox.json", OPEN_PROPOSAL)]);
        }
        saved_turn(&h, id, row, "SYN-1: Synthetic ticket", assigned.is_some());
        let inbox = std::fs::read_to_string(h.data.join("day/inbox.json")).unwrap_or_default();
        assert!(!broken || inbox == OPEN_PROPOSAL, "{id}: {inbox}");
        assert_eq!(
            inbox.contains("Add a task for SYN-2"),
            assigned == Some(JIRA_ASSIGNED),
            "{id}: {inbox}"
        );
    }
    let id = "rust29f-connector-jira-start";
    let mut h = connected(id, JIRA);
    no_hand_over(&mut h);
    jira_replies(&mut h, "{}", JIRA_TICKETS);
    age_cursors(&h);
    keep(&h);
    same(&h, ARGS, false, id);
    assert_ticket(&h, id, true);
}

/// A Jira source that fails does not stop the source after it. A ticket with
/// no key also stops only the inbox step of the rebuild that follows.
#[test]
fn a_work_turn_goes_on_after_a_failed_jira_connector_like_python() {
    strict(NOW);
    let github = CONNECTOR.strip_prefix("connectors:\n").unwrap();
    let expired = "{\"__status\": 401}";
    for (id, myself, search, row) in [
        (
            "rust29f-connector-jira-then-github",
            expired,
            expired,
            "work.collect.error",
        ),
        (
            "rust29f-connector-jira-no-key",
            "{}",
            JIRA_NO_KEY,
            "day.source.error",
        ),
    ] {
        let mut h = connected(id, &format!("{JIRA}{github}"));
        no_hand_over(&mut h);
        jira_replies(&mut h, myself, search);
        replies(&mut h, FOUND);
        age_cursors(&h);
        connector_turn(&h, id, row, true);
    }
}

/// A GitHub reply names each review address. The token goes only to the
/// origin of the settings, and no redirect takes it away. Python sends it to
/// any address, so this has no Python answer.
#[test]
fn a_github_token_stays_on_the_origin_of_its_settings() {
    strict(NOW);
    let bind = || std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let other = bind();
    other.set_nonblocking(true).unwrap();
    let port = other.local_addr().unwrap().port();
    let elsewhere = format!("http://localhost:{port}/repos/o/r");
    for (id, moved, row, found) in [
        ("rust29f-connector-origin", false, "connector.run", true),
        (
            "rust29f-connector-redirect",
            true,
            "work.collect.error",
            false,
        ),
    ] {
        let listener = bind();
        let api = format!("http://{}", listener.local_addr().unwrap());
        let repository = if moved {
            format!("{api}/repos/o/moved")
        } else {
            elsewhere.clone()
        };
        let mut reply: serde_json::Value = serde_json::from_str(FOUND).unwrap();
        reply["items"][0]["repository_url"] = repository.into();
        reply["items"][0]["number"] = 1.into();
        let reply = reply.to_string();
        let away = elsewhere.clone();
        serve_on(listener, move |head| {
            Some(if head.starts_with("get /repos/") {
                format!("HTTP/1.1 302 Found\r\nLocation: {away}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
            } else {
                ok(&reply)
            })
        });
        let h = connected(id, &format!("{CONNECTOR}  api: {api}\n"));
        age_cursors(&h);
        keep(&h);
        one_turn(&h, &Side::Native);
        let read = |rel: &str| std::fs::read_to_string(h.data.join(rel)).unwrap_or_default();
        let events = read("logs/events.jsonl");
        assert!(events.contains(row), "{id}: {events}");
        let saved = read("work/evidence.jsonl");
        assert_eq!(
            saved.contains("Sample connector change"),
            found,
            "{id}: {saved}"
        );
        assert!(other.accept().is_err(), "{id}: the other origin was asked");
    }
}

/// A running watcher with no work, ready for one turn. `keep` the home after
/// each later edit: a turn starts from the kept copy.
fn idle(id: &'static str) -> Home {
    let h = started(Setup {
        id,
        cli: &[ARGS],
        files: &[PLAIN],
    });
    edit_state(&h, |state| {
        state.insert("state".into(), "on".into());
    });
    age_cursors(&h);
    h
}

#[test]
fn a_turn_beside_an_empty_feed_or_evidence_file_matches_python() {
    strict(NOW);
    for (id, rel) in [
        ("rust29f-empty-evidence", "work/evidence.jsonl"),
        ("rust29f-empty-feed", "work/feed/events.jsonl"),
    ] {
        let h = idle(id);
        plant(&h, &[(rel, "")]);
        keep(&h);
        same_turn(&h, rel);
    }
}

/// `inbox.candidates` reads an absent title as empty text.
#[test]
fn a_turn_that_rebuilds_beside_a_note_with_no_title_matches_python() {
    strict(NOW);
    let h = idle("rust29f-untitled-note");
    plant(
        &h,
        &[
            (
                "work/tasks.yaml",
                "tasks:\n- id: t1\n  title: Ship the parser cleanup\n  status: open\n  source: user\n",
            ),
            (
                "work/evidence.jsonl",
                "{\"at\": \"2026-11-30T08:20:00Z\", \"id\": \"n1\", \"impact\": \"half the time\", \
                 \"kind\": \"note\"}\n",
            ),
            // A shipped result: the empty title must not answer its impact question.
            ("day/2026-11-30.jsonl", SHIPPED),
        ],
    );
    let _ = std::fs::remove_file(h.data.join("day/log-2026-11-30.md"));
    keep(&h);
    same_turn(&h, "a note with no title");
}

/// `int(version)` takes a bool and a float, and no turn reads the saved pid.
#[test]
fn a_turn_on_an_odd_watcher_state_matches_python() {
    strict(NOW);
    for (id, name, value) in [
        ("rust29f-version-bool", "version", serde_json::json!(true)),
        ("rust29f-version-float", "version", serde_json::json!(2.0)),
        ("rust29f-pid-text", "pid", serde_json::json!("x")),
        ("rust29f-pid-zero", "pid", serde_json::json!(0)),
    ] {
        let h = idle(id);
        edit_state(&h, |state| {
            state.insert(name.into(), value.clone());
        });
        keep(&h);
        same_turn(&h, id);
    }
}
