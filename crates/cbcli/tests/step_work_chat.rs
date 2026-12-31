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
        assert!(later["handover"].is_null());
        assert_eq!(report(read().args(issue), 0)["handover"]["text"], note);
        output(
            read()
                .args(["--issue", "43", "--handover", "note"])
                .env("CAREERBREW_NOW", "2026-12-16T12:00:00+00:00"),
            0,
        );
        assert!(report(read().args(issue), 1)["handover"].is_null());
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
        err.contains("Cannot write to the data folder. Run this command outside the sandbox."),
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
        assert_eq!(v["handover"].is_null(), n == "1");
    }
}
