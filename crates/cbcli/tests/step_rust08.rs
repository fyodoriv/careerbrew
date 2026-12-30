//! Parity cases for the rust-08 native handlers: `"pair.init"` and
//! `"pair.join"`.
//!
//! Each case builds a synthetic home with the Python CLI, then compares the
//! native binary and the console script with Python: stdout, exit code,
//! data-root files and event rows. The pairing key lies outside the data
//! root (under the scenario's `HOME`), so more tests read it after a native
//! run and check its bytes and mode. The tests run with no terminal, so
//! only the non-terminal branch is served.
mod common;
#[path = "common/oracle.rs"]
mod oracle;
#[path = "common/terminal.rs"]
mod terminal;
use oracle::{assert_same, prepare_setup, result};
use terminal::observe_typed;

use common::*;
use std::os::unix::fs::PermissionsExt;

const NOW: &str = "2026-11-20T09:00:00+00:00";

/// A synthetic Fernet key (bytes 0 to 31), never a real secret.
const KEY: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";

fn pair_key(home: &Home) -> std::path::PathBuf {
    home.home.join(".config/careerbrew/pair.key")
}

#[test]
fn pair_init_matches_python_in_a_personal_home() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "pair-init-personal",
        cli: &[],
        files: &[],
    });
    assert!(assert_same(&home, &["pair", "init"], true, "pair.init"));
}

#[test]
fn pair_init_prints_the_corporate_line_first() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "pair-init-corporate",
        cli: &[&["machine", "set", "corporate"]],
        files: &[],
    });
    assert!(assert_same(&home, &["pair", "init"], true, "pair.init"));
}

#[test]
fn pair_init_overwrites_an_existing_key() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "pair-init-again",
        cli: &[&["pair", "join", KEY]],
        files: &[],
    });
    assert!(assert_same(&home, &["pair", "init"], true, "pair.init"));
    let native = observe(&home, &["pair", "init"], &Side::Native);
    assert_eq!(native.code, Some(0));
    let written = std::fs::read_to_string(pair_key(&home)).unwrap();
    assert_eq!(written.len(), 44);
    assert!(written.ends_with('='));
    assert_ne!(written, KEY);
    let mode = std::fs::metadata(pair_key(&home)).unwrap().permissions();
    assert_eq!(mode.mode() & 0o777, 0o600);
}

#[test]
fn pair_join_matches_python_with_a_key_argument() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "pair-join-new",
        cli: &[],
        files: &[],
    });
    assert!(assert_same(
        &home,
        &["pair", "join", KEY],
        true,
        "pair.join"
    ));
    let native = observe(&home, &["pair", "join", KEY], &Side::Native);
    assert_eq!(native.code, Some(0));
    assert_eq!(std::fs::read_to_string(pair_key(&home)).unwrap(), KEY);
    let mode = std::fs::metadata(pair_key(&home)).unwrap().permissions();
    assert_eq!(mode.mode() & 0o777, 0o600);
}

#[test]
fn pair_join_replaces_an_existing_key() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "pair-join-again",
        cli: &[&["pair", "init"], &["machine", "set", "corporate"]],
        files: &[],
    });
    assert!(assert_same(
        &home,
        &["pair", "join", KEY],
        true,
        "pair.join"
    ));
}

/// #2901 row 21: with no key argument at a terminal, `join` asks for the key
/// without showing it, as `getpass` does.
#[test]
fn pair_join_reads_a_hidden_key_at_a_terminal() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "pair-join-terminal",
        cli: &[],
        files: &[],
    });
    for (typed, label) in [(KEY, "a key"), ("not-a-pairing-key", "not a key")] {
        let python = observe_typed(&home, &["pair", "join"], &Side::Python, typed);
        let native = observe_typed(&home, &["pair", "join"], &Side::Native, typed);
        assert_eq!(result(&native), result(&python), "{label}");
        assert!(!native.stdout.contains(typed), "{label}: shown");
    }
    observe_typed(&home, &["pair", "join"], &Side::Native, KEY);
    assert_eq!(std::fs::read_to_string(pair_key(&home)).unwrap(), KEY);
}

/// Ctrl-C and Ctrl-D at the hidden prompt give the echo back and save no key.
/// Ctrl-D ends as Python's `EOFError` does: the same exit code and events.
#[test]
fn ctrl_c_and_ctrl_d_at_the_key_prompt_give_the_echo_back() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "pair-join-keys",
        cli: &[],
        files: &[],
    });
    for (typed, code) in [(b"\x03", 130), (b"\x04", 1)] {
        restore(&home);
        assert_eq!(key_at_prompt(&home, typed), (Some(code), true), "{typed:?}");
        assert!(!pair_key(&home).exists(), "{typed:?}");
    }
    // Python's traceback holds paths: keep its exit code, events and files.
    let key = oracle::next_case();
    let start = oracle::start(&home, &["pair", "join"]);
    let python = oracle::answer(&key, start, || {
        let seen = common::observe_typed(&home, &["pair", "join"], &Side::Python, Some("\u{4}"));
        serde_json::json!([seen.code, seen.events, seen.files])
    });
    let ended = observe_typed(&home, &["pair", "join"], &Side::Native, "\u{4}");
    assert_eq!(
        serde_json::json!([ended.code, ended.events, ended.files]),
        python
    );
}

/// Types `keys` at the hidden prompt of `pair join`. Returns the exit code and
/// whether the echo is on once the command has ended.
fn key_at_prompt(home: &Home, keys: &[u8]) -> (Option<i32>, bool) {
    use std::io::{Read, Write};
    use std::os::fd::AsRawFd;
    use std::os::unix::process::CommandExt;

    // The test keeps the slave open, so it can read the attributes at the end.
    let (mut master, slave) = terminal_pair();
    let echo_of = |fd| {
        // SAFETY: tcgetattr initializes the termios of the open terminal.
        let mut attrs = unsafe { std::mem::zeroed::<libc::termios>() };
        assert_eq!(unsafe { libc::tcgetattr(fd, &mut attrs) }, 0);
        attrs.c_lflag & libc::ECHO != 0
    };
    let mut command = std::process::Command::new(BIN);
    base(&mut command, home);
    command
        .args(["pair", "join"])
        .stdin(slave.try_clone().unwrap())
        .stdout(slave.try_clone().unwrap())
        .stderr(slave.try_clone().unwrap());
    // SAFETY: only async-signal-safe calls, to give the child its terminal.
    unsafe {
        command.pre_exec(|| {
            if libc::setsid() < 0 || libc::ioctl(0, libc::TIOCSCTTY as _, 0) < 0 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
    let mut child = common::Reaped(command.spawn().unwrap());
    drop(command);
    let mut seen = Vec::new();
    // One limit for the prompt and the end together.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while !seen.ends_with(b"(hidden): ") || echo_of(slave.as_raw_fd()) {
        assert!(std::time::Instant::now() < deadline, "no hidden prompt");
        let mut ready = libc::pollfd {
            fd: master.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        // SAFETY: one initialized descriptor entry for an open file.
        if unsafe { libc::poll(&mut ready, 1, 10) } > 0 {
            let mut chunk = [0_u8; 512];
            let read = master.read(&mut chunk).unwrap();
            seen.extend_from_slice(&chunk[..read]);
        }
    }
    // Shown only on a failure: which key a child that stayed was given.
    eprintln!("typed {keys:?}");
    master.write_all(keys).unwrap();
    let status = common::read_terminal_until_end(&mut master, &mut child, &mut seen, deadline);
    // A Mac takes the slave handle away when the session leader ends; the
    // master still shows what the command left.
    let left = if cfg!(target_os = "macos") {
        master.as_raw_fd()
    } else {
        slave.as_raw_fd()
    };
    (status.code(), echo_of(left))
}

/// #2901 row 25: a `HOME` that ends in `/` names the same key file.
#[test]
fn pair_init_takes_a_home_that_ends_in_a_slash() {
    strict(NOW);
    let mut home = prepare_setup(&Setup {
        id: "pair-home-slash",
        cli: &[],
        files: &[],
    });
    let spelled = format!("{}/", home.home.display());
    with_env(&mut home, "HOME", &spelled);
    assert!(assert_same(&home, &["pair", "init"], true, "pair.init"));
    let native = observe(&home, &["pair", "init"], &Side::Native);
    assert_eq!(native.code, Some(0));
    assert_eq!(std::fs::read_to_string(pair_key(&home)).unwrap().len(), 44);
}

/// Both commands print through `say`: with terms to redact, the native
/// lines are Python's lines.
#[test]
fn pair_lines_are_redacted_as_say_does() {
    strict(NOW);
    const TERMS: (&str, &str) = (
        "sensitive-terms.txt",
        "paired\npassword manager\nexport level\n",
    );
    let personal = prepare_setup(&Setup {
        id: "pair-terms",
        cli: &[],
        files: &[TERMS],
    });
    assert!(assert_same(
        &personal,
        &["pair", "join", KEY],
        true,
        "pair.join"
    ));
    let joined = observe(&personal, &["pair", "join", KEY], &Side::Native);
    assert_eq!(joined.stdout, "[REDACTED]\n");
    assert_eq!(std::fs::read_to_string(pair_key(&personal)).unwrap(), KEY);
    assert!(assert_same(&personal, &["pair", "init"], true, "pair.init"));
    let made = observe(&personal, &["pair", "init"], &Side::Native);
    assert!(
        made.stdout.ends_with(
            " (not printed: stdout is not a terminal). Copy it to your [REDACTED] yourself.\n"
        ),
        "{}",
        made.stdout
    );
    let corporate = prepare_setup(&Setup {
        id: "pair-terms-corporate",
        cli: &[&["machine", "set", "corporate"]],
        files: &[TERMS],
    });
    assert!(assert_same(
        &corporate,
        &["pair", "init"],
        true,
        "pair.init"
    ));
    let made = observe(&corporate, &["pair", "init"], &Side::Native);
    assert!(
        made.stdout.starts_with("[REDACTED]: none. careerbrew "),
        "{}",
        made.stdout
    );
    assert_eq!(made.stdout.lines().count(), 2);
}

/// Every case where Python prints `error:` or reads stdin refuses natively,
/// and the console script then prints Python's result.
#[test]
fn pair_commands_refuse_what_python_must_run() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "pair-refusals",
        cli: &[],
        files: &[],
    });
    // Not a key: Python prints its `error:` line.
    assert_same(
        &home,
        &["pair", "join", "not-a-pairing-key"],
        false,
        "pair.join",
    );
    // No key: Python reads stdin.
    assert_same(&home, &["pair", "join"], false, "pair.join");
    // A profile that is not a map stops Python's `say`: the run goes to
    // Python before any key is written.
    let odd = prepare_setup(&Setup {
        id: "pair-odd-profile",
        cli: &[],
        files: &[("profile.yaml", "- one\n- two\n")],
    });
    for args in [&["pair", "init"][..], &["pair", "join", KEY]] {
        let native = observe(&odd, args, &Side::Native);
        assert_eq!(native.code, Some(64), "{args:?} must refuse");
        assert!(!pair_key(&odd).exists(), "{args:?} wrote before refusing");
    }
    // A machine file Python cannot read.
    let bad = prepare_setup(&Setup {
        id: "pair-bad-machine",
        cli: &[],
        files: &[("machine.yaml", "role: [unclosed\n")],
    });
    assert_same(&bad, &["pair", "init"], false, "pair.init");
    let native = observe(&bad, &["pair", "init"], &Side::Native);
    assert_eq!(native.code, Some(64));
    assert!(!pair_key(&bad).exists());
}

/// Negative controls: the comparison sees a planted difference (a personal
/// and a corporate home print different lines), and an extra argument is
/// a usage error that runs no handler.
#[test]
fn pair_negative_controls() {
    strict(NOW);
    let personal = prepare_setup(&Setup {
        id: "pair-control-personal",
        cli: &[],
        files: &[],
    });
    let corporate = prepare_setup(&Setup {
        id: "pair-control-corporate",
        cli: &[&["machine", "set", "corporate"]],
        files: &[],
    });
    let a = observe(&personal, &["pair", "init"], &Side::Native);
    let b = oracle::answer(
        "pair/corporate",
        oracle::start(&corporate, &["pair", "init"]),
        || oracle::result(&observe(&corporate, &["pair", "init"], &Side::Python)),
    );
    assert!(a.stdout.starts_with("pairing key written to "), "{a:?}");
    assert!(
        b["stdout"]
            .as_str()
            .unwrap()
            .starts_with("export level: none."),
        "{b:?}"
    );
    assert_ne!(oracle::result(&a), b);
    let extra = observe(&personal, &["pair", "join", KEY, "extra"], &Side::Native);
    assert_eq!(extra.code, Some(2));
    assert!(extra.stdout.is_empty() && extra.events.is_empty());
    assert!(!pair_key(&personal).exists());
}
