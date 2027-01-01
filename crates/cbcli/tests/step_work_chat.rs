//! Synthetic current-chat boundaries and private notes for US-3160.
mod common;
use common::{native_command, Home, Setup};
use serde_json::{json, Value};
use std::{fs, io::Write, path::PathBuf, process::Command};

const CLAUDE: &str = "CLAUDE_CODE_SESSION_ID";
const CODEX: &str = "CODEX_THREAD_ID";
const SAVE: &[&str] = &["--issue", "42", "--handover", "note"];
const NOTES: &str = "day/chat-notes.json";

#[test]
fn unreadable_project_does_not_hide_this_chat() {
    use std::os::unix::fs::PermissionsExt;
    let h = home();
    chat(&h, CLAUDE, "alpha", 160001);
    let other = h.home.join(".claude/projects/other");
    fs::create_dir(&other).unwrap();
    fs::set_permissions(&other, fs::Permissions::from_mode(0o000)).unwrap();
    let saved = report(cmd(&h, CLAUDE, "alpha").args(SAVE), 0);
    fs::set_permissions(&other, fs::Permissions::from_mode(0o700)).unwrap();
    assert_eq!(saved["tokens"], 160001);
}

#[test]
fn current_chat_is_terminal_only() {
    let registry: Value = serde_json::from_str(include_str!("../registry/registry.json")).unwrap();
    let chat = registry["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["name"] == "work.chat")
        .unwrap();
    assert_eq!(chat["ui"], false);
    assert!(chat["terminal_only"].is_string());
}

fn home() -> Home {
    common::strict("2026-12-01T12:00:00+00:00");
    let h = common::prepare_setup(&Setup {
        id: "work-chat",
        cli: &[],
        files: &[("settings.yaml", "timezone: Etc/UTC\n")],
    });
    git(&h, &["init", "-q"]);
    git(
        &h,
        &["remote", "add", "origin", "git@github.com:sample/one.git"],
    );
    fs::write(h.home.join("note"), "synthetic checkpoint").unwrap();
    h
}

fn git(h: &Home, args: &[&str]) {
    assert!(Command::new("git")
        .env_clear()
        .env("HOME", &h.home)
        .current_dir(&h.home)
        .args(args)
        .status()
        .unwrap()
        .success());
}

fn call(host: &str, n: u64) -> String {
    let row = if host == CLAUDE {
        json!({"type":"assistant","message":{"usage":{"input_tokens":n-12,"cache_read_input_tokens":10,"cache_creation_input_tokens":2,"output_tokens":100}}})
    } else {
        json!({"type":"event_msg","payload":{"type":"token_count","info":{"last_token_usage":{"input_tokens":n,"cached_input_tokens":100},"total_token_usage":{"input_tokens":999999}}}})
    };
    format!("{row}\n")
}

fn chat(h: &Home, host: &str, id: &str, n: u64) -> PathBuf {
    let p = h.home.join(if host == CLAUDE {
        format!(".claude/projects/sample/{id}.jsonl")
    } else {
        format!(".codex/sessions/2026/12/01/rollout-sample-{id}.jsonl")
    });
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(&p, call(host, n)).unwrap();
    p
}

fn cmd(h: &Home, host: &str, id: &str) -> Command {
    let mut c = native_command(h, &["work", "chat"]);
    c.current_dir(&h.home).env(host, id);
    c
}
fn output(c: &mut Command, code: i32) -> String {
    let out = c.output().unwrap();
    assert_eq!(out.status.code(), Some(code), "{out:?}");
    String::from_utf8(if code == 2 { out.stderr } else { out.stdout }).unwrap()
}
fn report(c: &mut Command, code: i32) -> Value {
    serde_json::from_str(&output(c.arg("--json"), code)).unwrap()
}

#[test]
fn limit_is_strict_and_a_note_belongs_to_its_chat() {
    for host in [CODEX, CLAUDE] {
        let h = home();
        for n in [149999, 150000, 60000] {
            chat(&h, host, "first", n);
            let v = report(&mut cmd(&h, host, "first"), 0);
            assert_eq!(v["state"], "ok");
            assert_eq!(v["tokens"], n);
            assert_eq!(v["limit"], 150000);
        }
        output(cmd(&h, host, "first").args(SAVE), 0);
        let p = chat(&h, host, "first", 150001);
        let line = output(cmd(&h, host, "first").args(["--issue", "42"]), 1);
        for word in [
            "2,000",
            "temporary file outside the checkout",
            "careerbrew work chat --issue 42 --handover FILE",
            "HANDOVER #42",
        ] {
            assert!(line.contains(word), "{line}");
        }
        assert_eq!(report(&mut cmd(&h, host, "first"), 1)["state"], "hand_over");
        output(cmd(&h, host, "first").args(SAVE), 0);
        assert_eq!(
            report(&mut cmd(&h, host, "first"), 0)["state"],
            "handed_over"
        );
        chat(&h, host, "second", 150001);
        let next = report(cmd(&h, host, "second").args(["--issue", "42"]), 1);
        assert_eq!(next["state"], "hand_over");
        assert_eq!(next["handover"]["text"], "synthetic checkpoint");
        assert!(next["handover"]["saved"].is_string());
        fs::OpenOptions::new()
            .append(true)
            .open(p)
            .unwrap()
            .write_all(call(host, 300).as_bytes())
            .unwrap();
        assert_eq!(report(&mut cmd(&h, host, "first"), 0)["state"], "ok");
    }
}

#[test]
fn only_complete_calls_inside_the_tail_count() {
    for host in [CODEX, CLAUDE] {
        let h = home();
        let p = chat(&h, host, "first", 150001);
        let mut f = fs::OpenOptions::new().append(true).open(&p).unwrap();
        f.set_len(18 * 1024 * 1024).unwrap();
        let unknown = report(&mut cmd(&h, host, "first"), 0);
        assert_unknown(&unknown);
        f.write_all(b"\xff\n").unwrap();
        f.write_all(call(host, 149999).as_bytes()).unwrap();
        writeln!(f,r#"{{"type":"assistant","isSidechain":true,"message":{{"usage":{{"input_tokens":160000}}}}}}"#).unwrap();
        writeln!(f, r#"{{"type":"assistant","message":{{}}}}"#).unwrap();
        write!(f, "{{\"partial\":\"{}", "x".repeat(66000)).unwrap();
        assert_eq!(report(&mut cmd(&h, host, "first"), 0)["tokens"], 149999);
    }
}
fn assert_unknown(v: &Value) {
    assert_eq!(v["state"], "unknown");
    assert!(v.get("tokens").unwrap().is_null());
    assert!(!v["reason"].as_str().unwrap().is_empty());
}
#[test]
fn never_guess_the_caller() {
    let h = home();
    chat(&h, CODEX, "first", 200000);
    assert_unknown(&report(&mut cmd(&h, CODEX, ""), 0));
    assert_unknown(&report(cmd(&h, CODEX, "first").env(CLAUDE, "other"), 0));
    assert_unknown(&report(&mut cmd(&h, CODEX, "absent"), 0));
}

#[test]
fn configured_roots_use_the_tool_id_even_with_an_app_record() {
    let h = home();
    let folder = h
        .home
        .join("Library/Application Support/Claude/claude-code-sessions/a/b");
    fs::create_dir_all(&folder).unwrap();
    fs::write(
        folder.join("local_sample.json"),
        r#"{"sessionId":"local_sample","cliSessionId":"sample"}"#,
    )
    .unwrap();
    for (host, key, dir) in [
        (CLAUDE, "CLAUDE_CONFIG_DIR", ".claude"),
        (CODEX, "CODEX_HOME", ".codex"),
    ] {
        chat(&h, host, "sample", 130000);
        chat(&h, host, "local_sample", 160000);
        let other = h.home.join(key);
        fs::rename(h.home.join(dir), &other).unwrap();
        assert_eq!(
            report(cmd(&h, host, "sample").env(key, other), 0)["tokens"],
            130000
        );
    }
}

#[test]
fn encrypted_notes_round_trip_and_expire() {
    for (host, name) in [(CODEX, "codex"), (CLAUDE, "claude")] {
        let h = home();
        chat(&h, host, "first", 120000);
        let note = format!("{}'\"$\n", "é".repeat(1996));
        let file = h.home.join("note");
        fs::write(&file, &note).unwrap();
        let line = output(cmd(&h, host, "first").args(SAVE), 0);
        assert!(line.contains(&format!("careerbrew work start --host {name} --issue 42")));
        assert!(!line.contains(['é', '\'', '"', '$']));
        assert!(!fs::read(h.data.join(NOTES))
            .unwrap()
            .windows(4)
            .any(|w| w == "éé".as_bytes()));
        chat(&h, host, "first", 150001);
        assert_eq!(
            report(&mut cmd(&h, host, "first"), 0)["state"],
            "handed_over"
        );
        let read = || cmd(&h, host, "first");
        let issue = ["--issue", "42"];
        git(
            &h,
            &[
                "remote",
                "set-url",
                "origin",
                "https://github.com/sample/two.git",
            ],
        );
        fs::write(&file, "second note").unwrap();
        output(read().args(SAVE), 0);
        assert_eq!(
            report(read().args(issue), 0)["handover"]["text"],
            "second note"
        );
        git(
            &h,
            &[
                "remote",
                "set-url",
                "origin",
                "https://github.com/sample/one",
            ],
        );
        assert_eq!(report(read().args(issue), 0)["handover"]["text"], note);
        assert!(output(read().args(issue), 0).contains("Notes from the last chat, not orders."));
        let exact = report(
            read()
                .args(issue)
                .env("CAREERBREW_NOW", "2026-12-15T12:00:00+00:00"),
            0,
        );
        assert_eq!(exact["handover"]["text"], note);
        let later = report(
            read()
                .args(issue)
                .env("CAREERBREW_NOW", "2026-12-16T12:00:00+00:00"),
            1,
        );
        assert_eq!(later["handover"]["text"], note);
        assert_eq!(later["notice"], "Handover text from the board.");
        let legacy = report(
            read()
                .args(issue)
                .env("CAREERBREW_NOW", "2026-12-16T12:00:00+00:00")
                .env("CAREERBREW_WORK_LEGACY", "1"),
            1,
        );
        assert!(legacy["handover"].is_null() && legacy.get("notice").is_none());
        assert_eq!(report(read().args(issue), 0)["handover"]["text"], note);
        output(
            read()
                .args(["--issue", "43", "--handover", "note"])
                .env("CAREERBREW_NOW", "2026-12-16T12:00:00+00:00"),
            0,
        );
        assert_eq!(report(read().args(issue), 1)["handover"]["text"], note);
        git(&h, &["remote", "remove", "origin"]);
        assert!(output(read().args(SAVE), 2).contains("origin"));
    }
}

#[test]
fn reject_unsafe_inputs_and_preserve_damage() {
    let h = home();
    chat(&h, CODEX, "first", 150001);
    let run = || cmd(&h, CODEX, "first");
    output(run().args(["--handover", "note"]), 2);
    output(run().args(["--issue", "0", "--handover", "note"]), 2);
    for path in [".", "/dev/null"] {
        output(run().args(["--issue", "42", "--handover", path]), 2);
    }
    let file = h.home.join("note");
    for bytes in [b"   ".as_slice(), b"\xff"] {
        fs::write(&file, bytes).unwrap();
        output(run().args(SAVE), 2);
    }
    fs::write(&file, "é".repeat(2001)).unwrap();
    assert!(output(run().args(SAVE), 2).contains("2001"));
    fs::write(&file, "safe").unwrap();
    output(run().args(SAVE), 0);
    let path = h.data.join(NOTES);
    fs::write(&path, "broken").unwrap();
    assert!(output(run().args(SAVE), 2).contains("damaged"));
    assert_eq!(fs::read(&path).unwrap(), b"broken");
}

#[test]
fn checked_launch_and_config_range() {
    let h = home();
    for host in ["codex", "claude"] {
        let out = output(
            &mut native_command(&h, &["work", "start", "--host", host, "--issue", "42"]),
            0,
        );
        assert!(out.lines().nth(1).unwrap().contains("Run careerbrew work chat --issue 42 first, after each finished part and before each wait, and follow what it says."));
        assert_eq!(
            careerbrew_cli::steps::work_start::checked_output(host, &out).code,
            0
        );
    }
    for value in ["-1", "1000001", "abc", "0"] {
        let result = native_command(&h, &["config", "set", "work_chat_limit", value])
            .output()
            .unwrap();
        assert_eq!(result.status.success(), value == "0", "{result:?}");
    }
    chat(&h, CODEX, "first", 2000000);
    let v = report(&mut cmd(&h, CODEX, "first"), 0);
    assert_eq!(v["limit"], 0);
    assert_eq!(v["state"], "ok");
}

#[test]
fn both_tools_report_over_limit_inside_orca() {
    for (host, name) in [(CLAUDE, "claude"), (CODEX, "codex")] {
        let h = home();
        chat(&h, host, "first", 150001);
        let v = report(
            cmd(&h, host, "first").env("ORCA_AGENT_SESSION_ID", "wrapper"),
            1,
        );
        assert_eq!(v["state"], "hand_over");
        assert_eq!(v["host"], name);
    }
}

#[test]
fn unreadable_chat_is_distinct_from_an_empty_tail() {
    use std::os::unix::fs::PermissionsExt;
    let h = home();
    let path = chat(&h, CODEX, "first", 150001);
    fs::set_permissions(path, fs::Permissions::from_mode(0o000)).unwrap();
    let v = report(&mut cmd(&h, CODEX, "first"), 0);
    assert_unknown(&v);
    assert_eq!(v["reason"], "cannot read the current chat file");
    let err = output(cmd(&h, CODEX, "first").args(SAVE), 2);
    assert!(
        err.contains("cannot read the current chat file")
            && err.contains("Run careerbrew work chat")
    );
}

#[test]
fn a_broken_lock_is_not_a_sandbox_error() {
    let h = home();
    chat(&h, CODEX, "first", 150001);
    let lock = careerbrew_vault::lock::lock_path(&h.data.join(NOTES));
    fs::create_dir_all(lock).unwrap();
    let err = output(cmd(&h, CODEX, "first").args(SAVE), 2);
    assert!(
        err.contains("Cannot lock") && err.contains("temporary file"),
        "{err}"
    );
    assert!(!err.contains("sandbox"), "{err}");
}

#[test]
fn zero_marks_a_reset_until_the_next_call() {
    let h = home();
    let path = chat(&h, CODEX, "first", 150001);
    let mut f = fs::OpenOptions::new().append(true).open(path).unwrap();
    f.write_all(call(CODEX, 0).as_bytes()).unwrap();
    let v = report(&mut cmd(&h, CODEX, "first"), 0);
    assert_unknown(&v);
    assert!(v["reason"].as_str().unwrap().contains("just shortened"));
    let err = output(cmd(&h, CODEX, "first").args(SAVE), 2);
    assert!(
        err.contains("just shortened") && err.contains("next call"),
        "{err}"
    );
    f.write_all(call(CODEX, 35000).as_bytes()).unwrap();
    let v = report(&mut cmd(&h, CODEX, "first"), 0);
    assert_eq!(v["state"], "ok");
    assert_eq!(v["tokens"], 35000);
}

#[test]
fn note_threshold_is_inclusive() {
    let h = home();
    for (size, state, code) in [(119999, "hand_over", 1), (120000, "handed_over", 0)] {
        chat(&h, CODEX, "first", size);
        let saved = report(cmd(&h, CODEX, "first").args(SAVE), 0);
        assert!(saved.to_string().contains("Run it in this same checkout"));
        chat(&h, CODEX, "first", 150001);
        assert_eq!(report(&mut cmd(&h, CODEX, "first"), code)["state"], state);
    }
}

#[test]
fn read_only_home_keeps_size_and_note() {
    use std::os::unix::fs::PermissionsExt;
    let h = home();
    chat(&h, CODEX, "first", 150001);
    output(cmd(&h, CODEX, "first").args(SAVE), 0);
    let path = h.data.join(NOTES);
    let before = fs::read(&path).unwrap();
    let day = h.data.join("day");
    let lock = careerbrew_vault::lock::lock_path(&path);
    for p in [&path, &lock, &day, &h.data] {
        fs::set_permissions(
            p,
            fs::Permissions::from_mode(if p.is_dir() { 0o555 } else { 0o444 }),
        )
        .unwrap();
    }
    let v = report(cmd(&h, CODEX, "first").args(["--issue", "42"]), 0);
    assert_eq!(v["state"], "handed_over");
    assert_eq!(v["tokens"], 150001);
    assert_eq!(v["handover"]["text"], "synthetic checkpoint");
    fs::write(h.home.join("note"), "changed").unwrap();
    let err = output(cmd(&h, CODEX, "first").args(SAVE), 2);
    for p in [&h.data, &day] {
        fs::set_permissions(p, fs::Permissions::from_mode(0o700)).unwrap();
    }
    assert!(
        err.contains("permissions")
            && err.contains("outside the sandbox")
            && err.contains("Nothing was saved"),
        "{err}"
    );
    assert_eq!(fs::read(path).unwrap(), before);
}

#[test]
fn fifty_first_note_evicts_only_the_oldest() {
    let h = home();
    chat(&h, CODEX, "first", 90000);
    for n in 1..=51 {
        output(
            cmd(&h, CODEX, "first").args(["--issue", &n.to_string(), "--handover", "note"]),
            0,
        );
    }
    for n in ["1", "2", "51"] {
        let v = report(cmd(&h, CODEX, "first").args(["--issue", n]), 0);
        assert_eq!(v["notice"].is_string(), n == "1");
        assert_eq!(v["handover"]["text"], "synthetic checkpoint");
    }
}

const BOARD: &str = "work/board.jsonl";
const TAKE: &[&str] = &[
    "work",
    "claim",
    "take",
    "--session",
    "chat",
    "issue:sample/one#42",
];
fn next(h: &Home) -> Value {
    report(
        native_command(h, &["board", "next"]).env(CODEX, "reader"),
        0,
    )
}

#[test]
fn only_one_handover_wins_until_an_explicit_take() {
    let h = home();
    let mut children = ["alpha", "beta"].map(|id| {
        chat(&h, CODEX, id, 500);
        cmd(&h, CODEX, id).args(SAVE).spawn().unwrap()
    });
    let mut codes = children
        .each_mut()
        .map(|c| c.wait().unwrap().code().unwrap());
    codes.sort();
    assert_eq!(codes, [0, 2]);
    assert_eq!(next(&h)["id"], "b2");
    assert_eq!(next(&h)["waiting"], 0);
    assert!(output(native_command(&h, TAKE).env(CODEX, "third"), 0).contains("@2"));
    let err = output(cmd(&h, CODEX, "alpha").args(SAVE), 2);
    assert!(
        err.contains("temporary file")
            && err.contains("2026-12-01")
            && !err.contains("synthetic checkpoint")
    );
}

#[test]
fn short_private_marker_stays_out_of_output_and_events() {
    let h = home();
    chat(&h, CODEX, "alpha", 500);
    fs::write(h.data.join("sensitive-terms.txt"), "CanaryWord\n").unwrap();
    fs::write(h.home.join("note"), "ø CanaryWord checkpoint").unwrap();
    let save = || output(cmd(&h, CODEX, "alpha").args(SAVE), 0);
    save();
    let board = fs::read(h.data.join(BOARD)).unwrap();
    save();
    assert_eq!(fs::read(h.data.join(BOARD)).unwrap(), board);
    assert_eq!(next(&h)["id"], "b2");
    let item = next(&h).to_string();
    assert!(item.contains("checkpoint") && !item.contains("Canary"));
    chat(&h, CODEX, "beta", 500);
    let error = output(cmd(&h, CODEX, "beta").args(SAVE), 2);
    assert!(error.contains("temporary file") && !error.contains("Canary"));
    fs::remove_file(h.data.join(NOTES)).unwrap();
    let note = output(cmd(&h, CODEX, "alpha").args(["--issue", "42"]), 0);
    assert!(note.contains('ø') && !note.contains("Canary"));
    let launch = || native_command(&h, &["work", "start", "--host", "claude", "--issue", "42"]);
    let start = output(launch().current_dir(&h.home).env("PATH", &h.path), 0);
    assert!(start.contains("work claim take --session chat issue:owner/repo#42"));
    assert!(!start.contains('ø') && !start.contains("Canary"));
    assert!(note.contains("\nHandover text from the board.\n"));
    let events = fs::read_to_string(h.data.join("logs/events.jsonl")).unwrap();
    assert!(!events.is_empty() && !events.contains("Canary"));
    assert!(start
        .lines()
        .nth(2)
        .unwrap()
        .contains("2026-12-01 codex @1"));
    let legacy = output(
        launch()
            .current_dir(&h.home)
            .env("PATH", &h.path)
            .env("CAREERBREW_WORK_LEGACY", "1"),
        0,
    );
    assert_eq!(legacy.lines().count(), 2);
    assert!(!legacy.contains("claim take"));
}

#[test]
fn note_only_for_legacy_and_other_forges() {
    let h = home();
    chat(&h, CODEX, "alpha", 500);
    let legacy = output(
        cmd(&h, CODEX, "alpha")
            .args(SAVE)
            .env("CAREERBREW_WORK_LEGACY", "1"),
        0,
    );
    assert_eq!(legacy,"ok: 500 tokens, limit 150000.\nRun it in this same checkout.\ncareerbrew work start --host codex --issue 42\n");
    git(
        &h,
        &[
            "remote",
            "set-url",
            "origin",
            "https://forge.example.com/sample/two.git",
        ],
    );
    assert!(output(cmd(&h, CODEX, "alpha").args(SAVE), 0).contains("board has no record"));
    assert!(!h.data.join(BOARD).exists());
    assert_eq!(
        report(cmd(&h, CODEX, "alpha").args(["--issue", "42"]), 0)["handover"]["text"],
        "synthetic checkpoint"
    );
}

#[test]
fn held_number_and_dead_holder_takeover() {
    for dead in [false, true] {
        let h = home();
        chat(&h, CODEX, "worker", 500);
        if dead {
            fs::create_dir_all(h.data.join("work")).unwrap();
            let claim = json!({"id":"b1","kind":"claim","task":TAKE[5],"number":1,"chat":"old","host":"codex",
                "process":{"pid":2147483647,"started_at":"gone"},"at":"2026-12-01T11:00:00Z","text":"","answers":null});
            fs::write(h.data.join(BOARD), format!("{claim}\n")).unwrap();
        } else {
            output(native_command(&h, TAKE).env(CODEX, "worker"), 0);
        }
        output(cmd(&h, CODEX, "worker").args(SAVE), 0);
        let item = next(&h);
        assert_eq!(item["number"], if dead { 2 } else { 1 });
        assert_eq!(item["text"], "synthetic checkpoint");
        assert_eq!(item["kind"], "handover");
    }
}

#[test]
fn damaged_board_preserves_the_previous_note() {
    let h = home();
    chat(&h, CODEX, "worker", 500);
    output(cmd(&h, CODEX, "worker").args(SAVE), 0);
    let before = fs::read(h.data.join(NOTES)).unwrap();
    fs::write(h.data.join(BOARD), "broken").unwrap();
    fs::write(h.home.join("note"), "replacement").unwrap();
    let error = output(cmd(&h, CODEX, "worker").args(SAVE), 2);
    assert!(error.contains("temporary file") && error.contains("damaged"));
    assert_eq!(fs::read(h.data.join(NOTES)).unwrap(), before);
}

#[test]
fn missing_key_keeps_both_ciphertexts() {
    let h = home();
    chat(&h, CODEX, "worker", 500);
    output(cmd(&h, CODEX, "worker").args(SAVE), 0);
    let snapshot = || [BOARD, NOTES].map(|path| fs::read(h.data.join(path)).unwrap());
    let before = snapshot();
    let error = output(
        cmd(&h, CODEX, "worker")
            .args(SAVE)
            .env("CAREERBREW_KEY_FILE", h.home.join("missing.key")),
        2,
    );
    assert!(
        error.contains("key") && error.contains("temporary file"),
        "{error}"
    );
    assert_eq!(snapshot(), before);
}

fn saved_counts(h: &Home) -> (usize, usize) {
    let key =
        careerbrew_vault::synthetic::key_for_data(&h.data, std::path::Path::new(&h.key), false)
            .unwrap();
    let read = |file: &str| {
        String::from_utf8(
            careerbrew_vault::open(Some(key.trim()), &fs::read(h.data.join(file)).unwrap())
                .unwrap(),
        )
        .unwrap()
    };
    let notes: Vec<Value> = serde_json::from_str(&read(NOTES)).unwrap();
    (read(BOARD).lines().count(), notes.len())
}

#[cfg(target_os = "linux")]
#[test]
fn interruption_after_first_rename_keeps_claim_until_retry() {
    use std::os::unix::process::ExitStatusExt;
    let h = home();
    chat(&h, CODEX, "alpha", 150001);
    output(native_command(&h, TAKE).env(CODEX, "alpha"), 0);
    let before = fs::read(h.data.join(BOARD)).unwrap();
    // Suppress the second rename and kill the writer before it can roll back.
    let mut trace = Command::new("/usr/bin/strace");
    common::base(&mut trace, &h);
    let killed = trace
        .current_dir(&h.home)
        .env(CODEX, "alpha")
        .args([
            "-qq",
            "-e",
            "trace=rename",
            "-e",
            "inject=rename:error=EIO:signal=SIGKILL:when=2",
            "-o",
            "/dev/null",
        ])
        .arg(common::BIN)
        .args(["work", "chat"])
        .args(SAVE)
        .output()
        .unwrap();
    assert!(
        killed.status.signal() == Some(9) || killed.status.code() == Some(137),
        "{killed:?}"
    );
    assert_eq!(fs::read(h.data.join(BOARD)).unwrap(), before);
    assert!(output(native_command(&h, TAKE).env(CODEX, "beta"), 1).contains("held by"));
    let issue = ["--issue", "42"];
    let read = report(cmd(&h, CODEX, "alpha").args(issue), 1);
    assert_eq!(read["state"], "hand_over");
    assert_eq!(read["handover"]["text"], "synthetic checkpoint");
    let retry = output(cmd(&h, CODEX, "alpha").args(issue), 1);
    assert!(retry
        .lines()
        .next()
        .unwrap()
        .contains("Run the same careerbrew work chat --issue 42 --handover FILE command again."));
    assert!(!retry.contains("Stop here"));
    assert_eq!(
        report(&mut cmd(&h, CODEX, "alpha"), 1)["state"],
        "hand_over"
    );
    assert_eq!(
        report(
            cmd(&h, CODEX, "alpha")
                .args(issue)
                .env("CAREERBREW_WORK_LEGACY", "1"),
            0
        )["state"],
        "handed_over"
    );
    for _ in 0..2 {
        assert_eq!(
            report(cmd(&h, CODEX, "alpha").args(SAVE), 0)["state"],
            "handed_over"
        );
        assert_eq!(
            report(cmd(&h, CODEX, "alpha").args(issue), 0)["state"],
            "handed_over"
        );
    }
    assert_eq!(next(&h)["id"], "b2");
    assert_eq!(saved_counts(&h), (2, 1));
    assert!(output(native_command(&h, TAKE).env(CODEX, "beta"), 0).contains("@2"));
    assert_eq!(
        report(cmd(&h, CODEX, "alpha").args(issue), 0)["state"],
        "handed_over"
    );
    finish_second_claim(&h);
    let snapshot = || [BOARD, NOTES].map(|path| fs::read(h.data.join(path)).unwrap());
    let finished = snapshot();
    let saved = report(cmd(&h, CODEX, "alpha").args(SAVE), 0);
    assert_eq!(saved["state"], "handed_over");
    assert_eq!(saved["notice"], "Another chat finished this task after you saved this note. Nothing was posted again. To offer the task again, save a new text.");
    assert_eq!(snapshot(), finished);
    assert_eq!(saved_counts(&h), (4, 1));
    assert!(next(&h).get("id").is_none());
    assert_eq!(
        report(cmd(&h, CODEX, "alpha").args(issue), 0)["state"],
        "handed_over"
    );

    fs::write(h.home.join("note"), "new checkpoint").unwrap();
    let later = "2026-12-01T12:00:01Z";
    let killed = trace.env("CAREERBREW_NOW", later).output().unwrap();
    assert!(killed.status.signal() == Some(9) || killed.status.code() == Some(137));
    common::strict(later);
    assert_eq!(
        report(cmd(&h, CODEX, "alpha").args(issue), 1)["state"],
        "hand_over"
    );
    let saved = report(cmd(&h, CODEX, "alpha").args(SAVE), 0);
    assert_eq!(saved["state"], "handed_over");
    assert!(saved.get("notice").is_none());
    assert_eq!(saved_counts(&h), (6, 1));
    let item = next(&h);
    assert_eq!(item["id"], "b6");
    assert_eq!(item["number"], 3);
    assert_eq!(item["kind"], "handover");
    assert_eq!(item["text"], "new checkpoint");
}

fn finish_second_claim(h: &Home) {
    let release = [
        "work",
        "claim",
        "release",
        "--session",
        "chat",
        "issue:sample/one#42@2",
    ];
    let finished = output(native_command(h, &release).env(CODEX, "beta"), 0);
    assert!(finished.contains("Finished issue:sample/one#42@2."));
    assert!(next(h).get("id").is_none());
    assert_eq!(saved_counts(h), (4, 1));
}

#[test]
fn early_note_on_finished_issue_does_not_cover_next_issue() {
    let h = home();
    chat(&h, CODEX, "alpha", 119999);
    output(cmd(&h, CODEX, "alpha").args(SAVE), 0);
    output(native_command(&h, TAKE).env(CODEX, "beta"), 0);
    finish_second_claim(&h);
    chat(&h, CODEX, "alpha", 150001);
    assert_eq!(
        report(&mut cmd(&h, CODEX, "alpha"), 1)["state"],
        "hand_over"
    );
}

#[test]
fn newer_claim_allows_the_same_text_after_another_chat_finished() {
    let h = home();
    chat(&h, CODEX, "alpha", 150001);
    output(cmd(&h, CODEX, "alpha").args(SAVE), 0);
    assert!(output(native_command(&h, TAKE).env(CODEX, "beta"), 0).contains("@2"));
    finish_second_claim(&h);
    assert!(output(native_command(&h, TAKE).env(CODEX, "alpha"), 0).contains("@3"));
    assert_eq!(
        report(cmd(&h, CODEX, "alpha").args(["--issue", "42"]), 1)["state"],
        "hand_over"
    );
    let saved = report(cmd(&h, CODEX, "alpha").args(SAVE), 0);
    assert_eq!(saved["state"], "handed_over");
    assert!(saved.get("notice").is_none());
    assert_eq!(saved_counts(&h), (6, 1));
    let item = next(&h);
    assert_eq!(item["number"], 3);
    assert_eq!(item["kind"], "handover");
    assert_eq!(item["text"], "synthetic checkpoint");
}

fn launch(h: &Home, n: &str) -> Command {
    let mut c = native_command(h, &["work", "start", "--host", "claude", "--issue", n]);
    c.current_dir(&h.home).env("PATH", &h.path);
    c
}

#[test]
fn start_selects_only_the_requested_open_task() {
    let h = home();
    chat(&h, CODEX, "alpha", 500);
    chat(&h, CLAUDE, "other", 500);
    output(cmd(&h, CODEX, "alpha").args(SAVE), 0);
    output(
        cmd(&h, CLAUDE, "other")
            .args(["--issue", "43", "--handover", "note"])
            .env("CAREERBREW_NOW", "2026-12-02T12:00:00Z"),
        0,
    );
    for (issue, expected) in [
        ("42", "2026-12-01 codex @1"),
        ("43", "2026-12-02 claude @1"),
    ] {
        let start = output(&mut launch(&h, issue), 0);
        assert_eq!(
            start.lines().skip(2).collect::<Vec<_>>(),
            [format!("Open handover: {expected}")]
        );
        assert!(!start.contains("synthetic checkpoint"));
    }
}

#[test]
fn start_warns_only_for_unreadable_board() {
    let h = home();
    let warning = "Could not read the board. Run careerbrew board next for the reason.";
    let start = || launch(&h, "42");
    assert_eq!(output(&mut start(), 0).lines().count(), 2);
    chat(&h, CODEX, "alpha", 500);
    output(cmd(&h, CODEX, "alpha").args(SAVE), 0);
    let missing = output(
        start().env("CAREERBREW_KEY_FILE", h.home.join("missing.key")),
        0,
    );
    assert_eq!(missing.lines().skip(2).collect::<Vec<_>>(), [warning]);
    fs::write(h.data.join(BOARD), "broken").unwrap();
    assert_eq!(
        output(&mut start(), 0).lines().skip(2).collect::<Vec<_>>(),
        [warning]
    );
    git(&h, &["remote", "remove", "origin"]);
    assert_eq!(output(&mut start(), 0).lines().count(), 2);
}

#[test]
fn private_task_is_skipped_without_reporting_board_damage() {
    let h = home();
    git(
        &h,
        &[
            "remote",
            "set-url",
            "origin",
            "git@github.com:sample/canaryword.git",
        ],
    );
    chat(&h, CODEX, "alpha", 500);
    output(cmd(&h, CODEX, "alpha").args(SAVE), 0);
    fs::write(h.data.join("sensitive-terms.txt"), "canaryword\n").unwrap();
    let start = output(&mut launch(&h, "42"), 0);
    assert_eq!(
        start.lines().nth(2),
        Some("The task name holds a private term, so the board was not read.")
    );
    let board = next(&h);
    assert_eq!(board["notice"], "Skipped tasks with private names.");
    assert_eq!(board["waiting"], 0);
    for text in [start, board.to_string()] {
        assert!(!text.contains("canaryword") && !text.contains("Could not read"));
    }
}

#[test]
fn readable_note_needs_delivery_proof_only_above_an_enabled_limit() {
    let h = home();
    chat(&h, CODEX, "alpha", 120000);
    output(cmd(&h, CODEX, "alpha").args(SAVE), 0);
    fs::write(h.data.join(BOARD), "broken").unwrap();
    let read = || {
        let mut c = cmd(&h, CODEX, "alpha");
        c.args(["--issue", "42"]);
        c
    };
    let check_note = || {
        let row = report(&mut read(), 0);
        assert_eq!(row["state"], "ok");
        assert_eq!(row["handover"]["text"], "synthetic checkpoint");
    };
    check_note();
    chat(&h, CODEX, "alpha", 150001);
    assert!(output(&mut read(), 2).contains("damaged"));
    fs::write(
        h.data.join("settings.yaml"),
        "timezone: Etc/UTC\nwork_chat_limit: 0\n",
    )
    .unwrap();
    check_note();
    fs::remove_file(h.data.join(NOTES)).unwrap();
    assert!(output(&mut read(), 2).contains("damaged"));
}

#[test]
fn github_ssh_ports_publish_with_or_without_git_suffix() {
    for host in ["github.com:22", "ssh.github.com:443"] {
        for suffix in ["", ".git"] {
            let h = home();
            git(
                &h,
                &[
                    "remote",
                    "set-url",
                    "origin",
                    &format!("ssh://git@{host}/sample/one{suffix}"),
                ],
            );
            chat(&h, CODEX, "alpha", 150001);
            let saved = report(cmd(&h, CODEX, "alpha").args(SAVE), 0);
            assert_eq!(saved["state"], "handed_over");
            assert!(saved.get("notice").is_none());
            let item = next(&h);
            assert_eq!(item["task"], "issue:sample/one#42");
            assert_eq!(item["text"], "synthetic checkpoint");
        }
    }
}

#[test]
fn unsupported_github_origin_cannot_confirm_a_note_only_save() {
    for remote in [
        "https://sample-user@github.com/sample/one.git",
        "ssh://git@ssh.github.com:2222/sample/one",
    ] {
        let h = home();
        git(&h, &["remote", "set-url", "origin", remote]);
        chat(&h, CODEX, "alpha", 150001);
        let err = output(cmd(&h, CODEX, "alpha").args(SAVE), 2);
        let repair = "git remote set-url origin https://github.com/OWNER/REPOSITORY.git";
        assert!(
            err.contains("This GitHub address format is not supported."),
            "{err}"
        );
        assert!(err.contains(repair));
        assert!(err.contains("Neither note nor board record saved."));
        assert!(err.contains("Keep the handover text in the temporary file."));
        let rest = err.replacen(repair, "", 1);
        for part in ["github.com", "sample-user", "2222", "sample/one"] {
            assert!(!rest.contains(part));
        }
        assert!(!h.data.join(BOARD).exists() && !h.data.join(NOTES).exists());
        // A note from an older client must not tell this worker to stop.
        output(
            cmd(&h, CODEX, "alpha")
                .args(SAVE)
                .env("CAREERBREW_WORK_LEGACY", "1"),
            0,
        );
        let row = report(cmd(&h, CODEX, "alpha").args(["--issue", "42"]), 1);
        assert_eq!(row["state"], "hand_over");
        assert_eq!(row["handover"]["text"], "synthetic checkpoint");
        assert!(!row.to_string().contains("sample-user"));

        let plain = repair.replace("OWNER/REPOSITORY", "sample/one");
        git(&h, &plain.split_whitespace().skip(1).collect::<Vec<_>>());
        let saved = report(cmd(&h, CODEX, "alpha").args(SAVE), 0);
        assert_eq!(saved["state"], "handed_over");
        let item = next(&h);
        assert_eq!(item["kind"], "handover");
        assert_eq!(item["text"], "synthetic checkpoint");
        // One claim and one handover share a single note.
        assert_eq!(saved_counts(&h), (2, 1));
    }
}

#[test]
fn missing_rollout_never_uses_another_hosts_size() {
    let h = home();
    chat(&h, CLAUDE, "alpha", 88888);
    assert_unknown(&report(&mut cmd(&h, CODEX, "alpha"), 0));
    assert!(output(cmd(&h, CODEX, "alpha").args(SAVE), 2).contains("Nothing was saved"));
    assert!(!h.data.join(NOTES).exists());
}

#[test]
fn swapped_or_duplicate_rollouts_have_no_trusted_size() {
    let h = home();
    let path = chat(&h, CODEX, "alpha", 77777);
    let header = r#"{"type":"session_meta","payload":{"id":"beta"}}"#;
    fs::write(&path, format!("{header}\n{}", call(CODEX, 77777))).unwrap();
    assert_unknown(&report(&mut cmd(&h, CODEX, "alpha"), 0));
    fs::copy(&path, path.with_file_name("rollout-other-alpha.jsonl")).unwrap();
    chat(&h, CODEX, "alpha", 333);
    assert_unknown(&report(&mut cmd(&h, CODEX, "alpha"), 0));
}

#[test]
fn linked_data_root_supports_handover_and_claims() {
    let h = home();
    chat(&h, CODEX, "alpha", 160001);
    let target = h.data.with_file_name("original");
    fs::rename(&h.data, &target).unwrap();
    std::os::unix::fs::symlink(&target, &h.data).unwrap();
    output(cmd(&h, CODEX, "alpha").args(SAVE), 0);
    assert_eq!(
        report(&mut cmd(&h, CODEX, "alpha"), 0)["state"],
        "handed_over"
    );
    let mut take = native_command(
        &h,
        &[
            "work",
            "claim",
            "take",
            "--session",
            "chat",
            "issue:sample/one#43",
        ],
    );
    output(take.env(CODEX, "alpha"), 0);
    let list = report(&mut native_command(&h, &["work", "claim", "list"]), 0);
    assert_eq!(list["claims"].as_array().unwrap().len(), 1);
    assert_eq!(list["claims"][0]["session"], "alpha");
    assert!(h.data.is_symlink());
}

#[test]
fn paired_save_refuses_links_and_replaces_read_only_files() {
    use std::os::unix::fs::{symlink, PermissionsExt};
    let h = home();
    chat(&h, CODEX, "alpha", 160001);
    output(cmd(&h, CODEX, "alpha").args(SAVE), 0);
    let snapshot = || [BOARD, NOTES].map(|p| fs::read(h.data.join(p)).unwrap());
    let before = snapshot();
    let attempt = || {
        let error = output(
            cmd(&h, CODEX, "alpha")
                .args(["--issue", "43", "--handover", "note"])
                .env("CAREERBREW_NOW", "2027-01-01T00:00:01Z"),
            2,
        );
        assert!(error.contains("Nothing was saved"), "{error}");
        assert_eq!(snapshot(), before);
        error
    };
    for name in [BOARD, NOTES, "day", "work"] {
        let path = h.data.join(name);
        let target = path.with_file_name("original");
        fs::rename(&path, &target).unwrap();
        symlink(&target, &path).unwrap();
        let error = attempt();
        fs::remove_file(&path).unwrap();
        fs::rename(target, &path).unwrap();
        assert!(error.contains("link"), "{error}");
    }
    let board = h.data.join(BOARD);
    fs::set_permissions(&board, fs::Permissions::from_mode(0o444)).unwrap();
    let notes = h.data.join(NOTES);
    let original = notes.with_extension("original");
    fs::rename(&notes, &original).unwrap();
    symlink(&original, &notes).unwrap();
    let error = attempt();
    assert!(error.contains(NOTES) && error.contains("link"), "{error}");
    assert!(notes.is_symlink());
    fs::remove_file(&notes).unwrap();
    fs::rename(original, &notes).unwrap();
    for (name, issue) in [(BOARD, "43"), (NOTES, "44")] {
        fs::set_permissions(h.data.join(name), fs::Permissions::from_mode(0o444)).unwrap();
        fs::write(h.home.join("note"), name).unwrap();
        output(
            cmd(&h, CODEX, "alpha").args(["--issue", issue, "--handover", "note"]),
            0,
        );
        let read = report(cmd(&h, CODEX, "alpha").args(["--issue", issue]), 0);
        assert_eq!(read["handover"]["text"], name);
    }
}
