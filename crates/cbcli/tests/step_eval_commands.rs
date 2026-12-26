//! The seven commands of the eval cases that the program used to hand over,
//! against recorded Python answers (#2440). The evals run them on an empty
//! home, so each runs there and in a plain one.
mod common;
#[path = "common/oracle.rs"]
mod oracle;
use common::*;

const NOW: &str = "2026-11-30T09:00:00+00:00";

#[test]
fn malformed_standup_proofs_match_python_without_writing() {
    strict(NOW);
    let mut home = oracle::prepare_setup(&Setup {
        id: "standup-invalid-proof",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("settings.yaml", "timezone: Etc/UTC\n"),
            (
                "work/standup.json",
                r#"{"rows":[{"title":"Order export"}]}"#,
            ),
            ("out/standup.html", "last good page"),
        ],
    });
    native_checkout(&mut home);
    let path = home._dir.path().join("proof.json");
    let args = ["work", "standup", "--proof", path.to_str().unwrap()];
    for (case, bad) in [
        ("list", r#"["a list"]"#),
        ("unknown", r#"{"Nope":{"verdict":"pass","proofs":[]}}"#),
        ("check", r#"{"Order export":"pass"}"#),
        (
            "verdict",
            r#"{"Order export":{"verdict":"maybe","proofs":[]}}"#,
        ),
        (
            "proofs",
            r#"{"Order export":{"verdict":"pass","proofs":"a link"}}"#,
        ),
    ] {
        std::fs::write(&path, bad).unwrap();
        let inputs = serde_json::json!([oracle::start(&home, &args), bad]);
        let expected = oracle::answer(&format!("bad-proof/{case}"), inputs, || {
            oracle::result(&observe(&home, &args, &Side::Python))
        });
        assert_eq!(expected["code"], 2, "{case}: {expected}");
        restore(&home);
        let rows = home.data.join("work/standup.json");
        let page = home.data.join("out/standup.html");
        let snapshot = || {
            [&rows, &page].map(|file| {
                (
                    std::fs::read(file).unwrap(),
                    std::fs::metadata(file).unwrap().modified().unwrap(),
                )
            })
        };
        let before = snapshot();
        let got = observe_current(&home, &args, &Side::Native);
        assert_eq!(oracle::result(&got), expected, "{case}");
        assert_eq!(snapshot(), before, "{case}");
        assert!(
            !home.data.join("work/standup-notes.json").exists(),
            "{case}"
        );
    }
}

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

/// A pipe and a redirected file on `/dev/stdin` are both served, and read
/// once: macOS shares a file's offset with `/dev/stdin`, so only there can a
/// second read fail.
#[test]
fn a_note_on_stdin_with_saved_rows_is_read_at_most_once() {
    use std::io::{Read, Write};
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    std::fs::create_dir_all(data.join("work")).unwrap();
    std::fs::write(data.join(".plaintext"), "").unwrap();
    std::fs::write(data.join("work/standup.json"), r#"{"rows":[]}"#).unwrap();
    let (mut reader, mut writer) = std::io::pipe().unwrap();
    writer.write_all(b"[]\n").unwrap();
    drop(writer);
    let run = |stdin: std::process::Stdio| {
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
        let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
        (output.status.code(), stderr)
    };
    let (code, stderr) = run(reader.try_clone().unwrap().into());
    assert_eq!(code, Some(0), "{stderr}");
    let mut left = String::new();
    reader.read_to_string(&mut left).unwrap();
    assert_eq!(left, "");
    let note = dir.path().join("note.json");
    std::fs::write(&note, "[]\n").unwrap();
    let (code, stderr) = run(std::fs::File::open(note).unwrap().into());
    assert_eq!(code, Some(0), "{stderr}");
}

/// The two rows that stayed: a note from standard input before any rows, and a
/// full folder written as `./name` (#2440).
#[test]
fn a_note_on_stdin_and_a_dotted_folder_answer_as_python() {
    use std::io::{Seek, Write};
    strict(NOW);
    let mut home = oracle::prepare_setup(&Setup {
        id: "eval-rest",
        cli: &[],
        files: &[(".plaintext", ""), ("settings.yaml", "timezone: Etc/UTC\n")],
    });
    native_checkout(&mut home);
    for folder in ["./docs", "./docs/", "././docs"] {
        let args = [
            "plugin",
            "new",
            "Example Org",
            "--dir",
            folder,
            "--no-prompt",
        ];
        let (seen, _) = oracle::compare_live(&home, &args, true, folder);
        assert_eq!(seen.code, Some(2), "{}", seen.stdout);
    }
    let cases = [
        ("-", "-"),
        ("/dev/stdin", "/dev/stdin"),
        ("pipe", "/dev/stdin"),
    ];
    for (case, name) in cases {
        let args = ["work", "standup", "--extra", name];
        let observe = |side| {
            restore(&home);
            let stdin: std::process::Stdio = if case == "pipe" {
                let (reader, mut writer) = std::io::pipe().unwrap();
                writer.write_all(b"[]\n").unwrap();
                reader.into()
            } else {
                let mut file = tempfile::tempfile().unwrap();
                file.write_all(b"[]\n").unwrap();
                file.rewind().unwrap();
                file.into()
            };
            observe_configured(&home, &args, &side, |cmd| {
                cmd.stdin(stdin)
                    .env("CAREERBREW_NATIVE_PYTHON", home.home.join("no-python"));
            })
        };
        let inputs = serde_json::json!([
            oracle::start(&home, &args),
            oracle::portable_args(&home, &args),
        ]);
        let expected = oracle::answer(&format!("stdin-before-rows/{case}"), inputs, || {
            oracle::result(&observe(Side::Python))
        });
        assert_eq!(expected["code"], 2, "{case}: {expected}");
        assert_eq!(oracle::result(&observe(Side::Native)), expected, "{case}");
    }
}

/// Two names for standard input on a pipe: the first gets every byte and the
/// second none, which Python refuses (#2440).
#[test]
fn two_names_for_one_pipe_answer_as_python() {
    use std::io::Write;
    strict(NOW);
    let mut home = oracle::prepare_setup(&Setup {
        id: "eval-two-names",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("settings.yaml", "timezone: Etc/UTC\n"),
            (
                "work/standup.json",
                r#"{"rows":[{"title":"Synthetic task"}]}"#,
            ),
        ],
    });
    native_checkout(&mut home);
    let talk: &[u8] = b"{\"Synthetic task\": \"Say it\"}\n";
    let rows: &[u8] = b"{\"rows\": [{\"title\": \"Synthetic task\"}]}\n";
    let cases: [(&str, [&str; 4], &[u8]); 5] = [
        (
            "rows-extra",
            ["--rows", "/dev/stdin", "--extra", "/dev/stdin"],
            rows,
        ),
        (
            "null",
            ["--talk", "/dev/stdin", "--extra", "/dev/stdin"],
            b"",
        ),
        (
            "talk-extra",
            ["--talk", "/dev/stdin", "--extra", "/dev/stdin"],
            talk,
        ),
        ("dash-extra", ["--talk", "-", "--extra", "/dev/stdin"], talk),
        (
            "extra-proof",
            ["--extra", "/dev/stdin", "--proof", "/dev/stdin"],
            b"[]\n",
        ),
    ];
    for (case, flags, bytes) in cases {
        let args = [&["work", "standup"][..], &flags].concat();
        let observe = |side| {
            restore(&home);
            let stdin: std::process::Stdio = if case == "null" {
                std::process::Stdio::null()
            } else {
                let (reader, mut writer) = std::io::pipe().unwrap();
                writer.write_all(bytes).unwrap();
                reader.into()
            };
            observe_configured(&home, &args, &side, |cmd| {
                cmd.stdin(stdin)
                    .env("CAREERBREW_NATIVE_PYTHON", home.home.join("no-python"));
            })
        };
        let inputs = serde_json::json!([
            oracle::start(&home, &args),
            oracle::portable_args(&home, &args),
        ]);
        let expected = oracle::answer(&format!("two-names/{case}"), inputs, || {
            oracle::result(&observe(Side::Python))
        });
        assert_eq!(expected["code"], 2, "{case}: {expected}");
        assert_eq!(oracle::result(&observe(Side::Native)), expected, "{case}");
    }
}

/// An input that cannot be opened before a named pipe gets Python's line, and
/// neither side waits for a writer (#2440).
#[test]
fn an_input_that_cannot_be_opened_answers_as_python() {
    use std::os::unix::fs::PermissionsExt;
    strict(NOW);
    let mut home = oracle::prepare_setup(&Setup {
        id: "eval-unopened",
        cli: &[],
        files: &[(".plaintext", ""), ("settings.yaml", "timezone: Etc/UTC\n")],
    });
    native_checkout(&mut home);
    let fifo = home.home.join("note.fifo");
    let missing = home.home.join("missing.json");
    let pipe = fifo.to_str().unwrap();
    let gone = missing.to_str().unwrap();
    for case in ["missing", "locked", "odd-name"] {
        let mut args = vec!["work", "standup", "--extra", pipe];
        if case == "missing" {
            args.extend(["--rows", gone]);
        }
        // Python prints the path as `pathlib` spells it, in quotes of its own.
        if case == "odd-name" {
            args.extend(["--rows", "./gone's//file.json"]);
        }
        let observe = |side| {
            restore(&home);
            let _ = std::fs::remove_file(&fifo);
            // No `mkfifo` program: the replay run does not have it on its `PATH`.
            let name = std::ffi::CString::new(fifo.as_os_str().as_encoded_bytes()).unwrap();
            assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
            if case == "locked" {
                std::fs::set_permissions(&fifo, std::fs::Permissions::from_mode(0o000)).unwrap();
            }
            observe_configured(&home, &args, &side, |cmd| {
                cmd.env("CAREERBREW_NATIVE_PYTHON", home.home.join("no-python"));
            })
        };
        let _ = std::fs::remove_file(&fifo);
        let inputs = serde_json::json!([
            oracle::start(&home, &args),
            oracle::portable_args(&home, &args),
        ]);
        let expected = oracle::answer(&format!("unopened/{case}"), inputs, || {
            oracle::result(&observe(Side::Python))
        });
        assert_eq!(expected["code"], 2, "{case}: {expected}");
        assert_eq!(oracle::result(&observe(Side::Native)), expected, "{case}");
    }
}
