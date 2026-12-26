//! The seven commands of the eval cases that the program used to hand over,
//! against recorded Python answers (#2440). The evals run them on an empty
//! home, so each runs there and in a plain one.
mod common;
#[path = "common/oracle.rs"]
mod oracle;
use common::*;

const NOW: &str = "2026-11-30T09:00:00+00:00";

#[test]
fn the_eval_commands_answer_as_python() {
    strict(NOW);
    let extra = "tests/fixtures/standup/extra.json";
    let proof = "tests/fixtures/standup/proof.json";
    let commands: [(&str, &[&str], i32); 9] = [
        ("config", &["config"], 0),
        ("extra", &["work", "standup", "--extra", extra], 2),
        ("proof", &["work", "standup", "--proof", proof], 2),
        (
            "literal token",
            &["connect", "slack", "--ref", "xoxp-literal"],
            2,
        ),
        (
            "non-empty folder",
            &["plugin", "new", "Example Org", "--dir", ".", "--no-prompt"],
            2,
        ),
        (
            "handled kind",
            &["day", "update", "/careerbrew", "--handled", "branch:main"],
            2,
        ),
        (
            "handled space",
            &["day", "update", "/careerbrew", "--handled", "pr:a b"],
            2,
        ),
        (
            // The step check comes before the value check.
            "handled step",
            &["day", "update", "/no-such-step", "--handled", "branch:main"],
            2,
        ),
        (
            "unknown session",
            &[
                "work",
                "agent",
                "event",
                "bot",
                "x",
                "--session",
                "no-such-session",
            ],
            2,
        ),
    ];
    for (id, files) in [
        ("eval-empty", &[][..]),
        (
            "eval-plain",
            &[(".plaintext", ""), ("settings.yaml", "timezone: Etc/UTC\n")][..],
        ),
    ] {
        let mut home = oracle::prepare_setup(&Setup {
            id,
            cli: &[],
            files,
        });
        // The pinned console script names its own, older checkout.
        native_checkout(&mut home);
        for (label, args, code) in commands {
            let (seen, _) = oracle::compare_live(&home, args, true, label);
            assert_eq!(seen.code, Some(code), "{id} {label}: {}", seen.stdout);
        }
    }
}

/// Python reads a note itself, so the program must leave stdin unread when it
/// hands over. Only macOS shares a redirected file's offset with
/// `/dev/stdin`, so on Linux the file half cannot fail.
#[test]
fn a_note_on_stdin_with_saved_rows_stays_unread() {
    use std::io::{Read, Seek, Write};
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    std::fs::create_dir_all(data.join("work")).unwrap();
    std::fs::write(data.join(".plaintext"), "").unwrap();
    std::fs::write(data.join("work/standup.json"), r#"{"rows":[]}"#).unwrap();
    let (mut reader, mut writer) = std::io::pipe().unwrap();
    writer.write_all(b"[]\n").unwrap();
    drop(writer);
    let hand_over = |stdin: std::process::Stdio| {
        let output = std::process::Command::new(BIN)
            .args(["work", "standup", "--extra", "/dev/stdin"])
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", dir.path())
            .env("CAREERBREW_HOME", &data)
            .env("CAREERBREW_KEY_FILE", dir.path().join("backup.key"))
            .env("CAREERBREW_LLM", "off")
            .env("CAREERBREW_NOTIFY", "off")
            .env("DO_NOT_TRACK", "1")
            .stdin(stdin)
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(64), "{stderr}");
    };
    hand_over(reader.try_clone().unwrap().into());
    let mut left = String::new();
    reader.read_to_string(&mut left).unwrap();
    assert_eq!(left, "[]\n");
    let note = dir.path().join("note.json");
    std::fs::write(&note, "[]\n").unwrap();
    let mut file = std::fs::File::open(note).unwrap();
    hand_over(file.try_clone().unwrap().into());
    assert_eq!(file.stream_position().unwrap(), 0);
}
