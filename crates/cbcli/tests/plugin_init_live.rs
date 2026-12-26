//! Plugin command cases that no recording can hold, checked against fixed
//! facts (`common/facts.rs`, #2247): a signed release has a new signing key
//! and commit id on each run, the token prompt needs a terminal, and a refused
//! clone prints a random folder name, or a line that is cut at a length which
//! that name changes.
//! A home whose sealed lock no key opens has new cipher bytes on each run.
mod common;
#[path = "common/facts.rs"]
mod facts;
#[path = "python_need/home.rs"]
mod signed_home;
use common::{observe_current, restore, Home, Observed, Setup, Side};

const PLUGIN_LOCK: &str = "plugins.lock.json";

/// Runs `args` on the saved home and saves what they left.
fn prepare(h: &Home, args: &[&str]) {
    restore(h);
    let done = observe_current(h, args, &Side::Native);
    assert_eq!(done.code, Some(0), "{}", done.stdout);
    let live = h.home.parent().unwrap();
    let saved = live.with_file_name("snap");
    std::fs::remove_dir_all(&saved).unwrap();
    common::copy_tree(live, &saved);
}

fn home() -> Home {
    common::strict("2026-12-03T10:00:00");
    facts::prepare(&Setup {
        id: "plugin-init",
        cli: &[&["init"]],
        files: &[("sensitive-terms.txt", "zyxquo-works\n")],
    })
}

/// The signed release home, with the folders that differ per run named.
fn signed() -> Home {
    let mut h = signed_home::snapshot(true);
    facts::portable_home(&mut h);
    h
}

/// Change one field of the synthetic signed release in the saved home.
fn change_release(h: &Home, field: &str, value: serde_json::Value) {
    use careerbrew_vault::{store::Store, synthetic::key_for_data};
    let saved = h._dir.path().join("snap");
    let root = saved.join("records");
    let key = saved.join("home/key");
    let keys = |create| key_for_data(&root, &key, create);
    let store = Store::new(&root, true, &keys);
    let path = root.join(PLUGIN_LOCK);
    let mut lock: serde_json::Value =
        serde_json::from_str(&store.read_text(&path, None, false).unwrap().unwrap()).unwrap();
    lock["plugins"]["demo"][field] = value;
    store.write_text(&path, &lock.to_string()).unwrap();
}

fn commit(repo: &std::path::Path, manifest: &str) {
    std::fs::write(repo.join("careerbrew-plugin.yaml"), manifest).unwrap();
    for args in [&["add", "-A"][..], &["commit", "-qm", "synthetic"]] {
        let done = std::process::Command::new("git")
            .current_dir(repo)
            .env("GIT_AUTHOR_DATE", "2026-11-20T09:00:00Z")
            .env("GIT_COMMITTER_DATE", "2026-11-20T09:00:00Z")
            .args([
                "-c",
                "user.name=Synthetic",
                "-c",
                "user.email=s@example.invalid",
            ])
            .args(args)
            .status()
            .unwrap();
        assert!(done.success());
    }
}

/// Cuts a git message after `both`. careerbrew keeps 200 characters of git's
/// output, and that output starts with the clone's own temporary folder, so on
/// a Mac, with its long temporary path, the last line loses more. Linux paths
/// are short: nothing is cut there, so the whole line stays.
fn until_the_cut(line: &str, both: &str) -> String {
    match line.find(both) {
        Some(at) if !cfg!(target_os = "linux") => line[..at + both.len()].to_owned(),
        _ => line.to_owned(),
    }
}

#[test]
fn scaffold_retains_the_signed_release_and_its_terms() {
    common::strict("2026-12-03T10:00:00");
    let h = signed();
    let serial = "18446744073709551617";
    change_release(&h, "serial", serde_json::from_str(serial).unwrap());
    let args = ["plugin", "new", "Samplekit", "--no-prompt"];
    let out = facts::check(&h, &args, "second plugin");
    assert_eq!(out.code, Some(0), "{}", out.stdout);
    let listed = observe_current(&h, &["plugin", "list"], &Side::Native);
    assert!(listed.stdout.contains("demo"), "{}", listed.stdout);
    assert!(listed.stdout.contains("tag=v1"), "{}", listed.stdout);
    assert!(h.data.join("plugins/demo/terms.txt").is_file());
    assert!(h.data.join("plugins/samplekit").is_dir());
    let keys = |create| careerbrew_vault::synthetic::key_for_data(&h.data, h.key.as_ref(), create);
    let store = careerbrew_vault::store::Store::new(&h.data, true, &keys);
    let lock = store
        .read_text(&h.data.join(PLUGIN_LOCK), None, false)
        .unwrap()
        .unwrap();
    assert!(lock.contains(serial));
}

#[test]
fn scaffold_prompts_and_stores_or_skips_a_connector_token() {
    let mut h = home();
    common::fake_tools(
        &mut h,
        &[(
            "security",
            r#"test "$1" = "-i" || exit 1
            read -r command
            case "$command" in
                *" -w synthetic-test-value") touch "$CAREERBREW_HOME/work/connector-saved" ;;
                *) exit 1 ;;
            esac"#,
        )],
    );
    std::fs::write(
        h._dir.path().join("snap/data/settings.yaml"),
        "run_pages: false\n",
    )
    .unwrap();
    let args = ["plugin", "new", "Samplekit", "--connect", "slack"];
    for response in ["", "synthetic-test-value"] {
        let got = facts::check_run(
            &h,
            "the token prompt",
            |side| {
                restore(&h);
                match side {
                    Side::Native => answered(&h, &args, response),
                    _ => python_answered(&h, &args, response),
                }
            },
            |_| {},
        );
        assert_eq!(got.code, Some(0), "{got:?}");
        assert!(got.stdout.contains("Enter to skip"));
        assert!(!got.stdout.contains("synthetic-test-value"));
        assert_eq!(
            h.data.join("work/connector-saved").exists(),
            !response.is_empty()
        );
    }
}

/// Runs the native binary on a terminal and types `response` at its prompt.
fn answered(h: &Home, args: &[&str], response: &str) -> Observed {
    use std::io::{Read, Write};
    let (mut reader, terminal) = common::terminal_pair();
    let mut cmd = std::process::Command::new(common::BIN);
    common::base(&mut cmd, h);
    cmd.args(args)
        .stdin(terminal.try_clone().unwrap())
        .stdout(terminal.try_clone().unwrap())
        .stderr(terminal);
    // SAFETY: this closure calls only async-signal-safe libc operations on
    // the child's stdin, to give it the synthetic terminal as its own.
    unsafe {
        std::os::unix::process::CommandExt::pre_exec(&mut cmd, || {
            if libc::setsid() < 0 || libc::ioctl(0, libc::TIOCSCTTY as _, 0) < 0 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
    let mut child = cmd.spawn().unwrap();
    drop(cmd);
    let prompt = "token for samplekit (input hidden, Enter to skip): ";
    let (mut out, mut sent, mut chunk) = (Vec::new(), false, [0; 4096]);
    loop {
        match reader.read(&mut chunk) {
            Ok(0) => break,
            Ok(read) => out.extend_from_slice(&chunk[..read]),
            // Linux reports EIO after the last terminal handle closes.
            Err(_) => break,
        }
        if !sent && String::from_utf8_lossy(&out).contains(prompt) {
            // The prompt turns the echo off after it prints.
            std::thread::sleep(std::time::Duration::from_millis(100));
            reader
                .write_all(format!("{response}\n").as_bytes())
                .unwrap();
            sent = true;
        }
    }
    let status = child.wait().unwrap();
    let stdout = String::from_utf8(out).unwrap().replace("\r\n", "\n");
    common::observation(
        h,
        std::process::Output {
            status,
            stdout: stdout.into_bytes(),
            stderr: Vec::new(),
        },
    )
}

/// The same run in Python, only for the run that takes the facts.
fn python_answered(h: &Home, args: &[&str], response: &str) -> Observed {
    let pty = r#"
import errno, os, pty, select, signal, sys, time
pid, fd = pty.fork()
if pid == 0:
    os.execv(sys.argv[1], sys.argv[1:])
out = b""
sent = False
deadline = time.monotonic() + 30
while True:
    if not select.select([fd], [], [], max(0, deadline - time.monotonic()))[0]:
        os.kill(pid, signal.SIGKILL)
        os.waitpid(pid, 0)
        raise RuntimeError("plugin did not finish its terminal prompt")
    try:
        chunk = os.read(fd, 65536)
    except OSError as e:
        if e.errno != errno.EIO:
            raise
        break
    if not chunk:
        break
    out += chunk
    if not sent and b"token for samplekit (input hidden, Enter to skip): " in out:
        time.sleep(0.1)
        os.write(fd, os.environ["SYNTHETIC_RESPONSE"].encode() + b"\n")
        sent = True
_, status = os.waitpid(pid, 0)
sys.stdout.buffer.write(out.replace(b"\r\n", b"\n"))
sys.exit(os.waitstatus_to_exitcode(status))
"#;
    let py = common::repo().join(".venv/bin/python");
    let mut cmd = std::process::Command::new(&py);
    cmd.arg("-c")
        .arg(pty)
        .arg(&py)
        .args(["-m", "careerbrew"])
        .args(args);
    common::base(&mut cmd, h);
    cmd.env("CAREERBREW_NATIVE", "off")
        .env("SYNTHETIC_RESPONSE", response);
    common::observation(h, cmd.output().unwrap())
}

#[test]
fn missing_plugin_tree_stays_missing() {
    common::strict("2026-12-03T10:00:00");
    let h = signed();
    std::fs::rename(
        h._dir.path().join("snap/records/plugins"),
        h._dir.path().join("saved-plugins"),
    )
    .unwrap();
    for args in [
        &["plugin", "new", "Samplekit", "--no-prompt"][..],
        &["plugin", "refresh"],
    ] {
        common::assert_refused_unwritten(&h, args, "missing plugin folder");
    }
}

#[test]
fn signed_refresh_hands_off_uncertain_sources_and_verifiers() {
    common::strict("2026-12-03T10:00:00");
    let mut h = signed();
    common::with_env(&mut h, "GIT_ALLOW_PROTOCOL", "file");
    let path = h.path.clone();
    let saved = h._dir.path().join("snap/records").join(PLUGIN_LOCK);
    let original = std::fs::read(&saved).unwrap();
    let exec = h._dir.path().join("exec");
    std::fs::create_dir(&exec).unwrap();
    std::os::unix::fs::symlink("/usr/bin/ssh-keygen", exec.join("ssh-keygen")).unwrap();
    let args = ["plugin", "refresh"];
    for case in [
        "relative PATH",
        "Git verifier",
        "remote",
        "local path",
        "relative signer",
        "invalid tag",
    ] {
        h.path.clone_from(&path);
        h.env.retain(|(key, _)| key != "GIT_EXEC_PATH");
        std::fs::write(&saved, &original).unwrap();
        match case {
            "relative PATH" => {
                // It reaches the verifier from the CLI or its Git checkout.
                let parents = "../".repeat(exec.components().count() + 8);
                let relative = format!("{parents}{}", exec.strip_prefix("/").unwrap().display());
                h.path.push(':');
                h.path.push_str(&relative);
            }
            "Git verifier" => common::with_env(&mut h, "GIT_EXEC_PATH", exec.to_str().unwrap()),
            "remote" => change_release(&h, "source", "https://example.com/plugin.git".into()),
            "local path" => change_release(&h, "local_path", h.home.to_str().unwrap().into()),
            "relative signer" => change_release(&h, "signer", "signers".into()),
            "invalid tag" => {
                h.path = "/usr/bin:/bin".into();
                change_release(&h, "tag", "-invalid".into());
                let out = facts::check(&h, &args, case);
                assert_eq!(out.code, Some(2));
                assert!(out.stdout.contains("release verification failed"));
                continue;
            }
            _ => unreachable!(),
        }
        common::assert_refused_unwritten(&h, &args, case);
    }
}

#[test]
fn valid_tag_needs_both_a_signer_file_and_a_verifier() {
    common::strict("2026-12-03T10:00:00");
    let mut h = signed();
    let args = ["plugin", "refresh"];
    common::with_env(&mut h, "GIT_ALLOW_PROTOCOL", "file");
    change_release(&h, "tag", "v1".into());
    let signer = h._dir.path().join("signers");
    assert!(signer.is_file());
    let verifier = std::path::Path::new(&h.path).join("ssh-keygen");
    assert!(!verifier.exists());
    let out = facts::check(&h, &args, "missing verifier");
    assert_eq!(out.code, Some(2));
    assert!(out.stdout.contains("release verification failed"));
    std::os::unix::fs::symlink("/usr/bin/ssh-keygen", &verifier).unwrap();
    assert!(verifier.is_file());
    let out = facts::check(&h, &args, "valid tag, signer and PATH verifier");
    assert_eq!(out.code, Some(0));
    let other = signed();
    std::fs::copy(other._dir.path().join("signers"), &signer).unwrap();
    restore(&h);
    let before = std::fs::read(h.data.join(PLUGIN_LOCK)).unwrap();
    let out = facts::check(&h, &args, "wrong signer");
    assert_eq!(out.code, Some(2));
    assert!(out.stdout.contains("release verification failed"));
    assert_eq!(std::fs::read(h.data.join(PLUGIN_LOCK)).unwrap(), before);
    std::fs::remove_file(signer).unwrap();
    let out = facts::check(&h, &args, "missing signer file");
    assert_eq!(out.code, Some(2));
    assert!(out.stdout.contains("release verification failed"));
}

#[test]
fn another_transport_is_cloned_or_refused_like_python() {
    let h = home();
    let release = [
        "plugin",
        "add",
        "http://127.0.0.1:1/demo.git@v1",
        "--signer",
        "ssh-ed25519 AAAA",
    ];
    facts::check(&h, &release, "release over http");
    // The clone names its own temporary folder, so compare without that line.
    let clone = ["plugin", "add", "git://127.0.0.1:1/demo.git"];
    let out = facts::check_run(
        &h,
        "clone over git",
        |side| common::observe(&h, &clone, side),
        |got| {
            got.stdout = got
                .stdout
                .lines()
                .filter(|line| !line.contains("Cloning into"))
                .map(|line| until_the_cut(line, "fatal: unable to connect to 127.0.0.1:"))
                .collect::<Vec<_>>()
                .join("\n");
        },
    );
    assert!(out
        .stdout
        .contains("fatal: unable to connect to 127.0.0.1:"));
}

#[test]
fn a_renamed_git_source_is_refreshed_like_python() {
    let h = home();
    let repo = h._dir.path().join("snap/home").join("remote");
    std::fs::create_dir_all(&repo).unwrap();
    let done = std::process::Command::new("git")
        .current_dir(&repo)
        .args(["init", "-q"])
        .status()
        .unwrap();
    assert!(done.success());
    commit(&repo, "name: acme\nversion: '1'\n");
    let url = format!("file://{}", h.home.join("remote").display());
    prepare(&h, &["plugin", "add", &url]);
    commit(&repo, "name: renamed\nversion: '2'\n");
    let out = facts::check_run(
        &h,
        "a renamed source",
        |side| common::observe(&h, &["plugin", "refresh"], side),
        // The files of git itself change with its version and its clock.
        |got| {
            got.files.retain(|line| {
                !line.contains(".git/")
                    || line.contains(".git/HEAD ")
                    || line.contains(".git/config ")
            });
        },
    );
    assert_eq!(out.code, Some(0), "{out:?}");
}

#[test]
fn a_file_as_a_source_gets_the_clone_error() {
    let h = home();
    std::fs::write(
        h._dir.path().join("snap/home").join("notes.txt"),
        "synthetic\n",
    )
    .unwrap();
    let file = h.home.join("notes.txt").to_str().unwrap().to_owned();
    let args = ["plugin", "add", &file];
    // Git's later lines name the clone's own temporary folder, cut at 200
    // characters, so compare the first line.
    let out = facts::check_run(
        &h,
        "a file as a source",
        |side| common::observe(&h, &args, side),
        |got| {
            let first = got
                .stdout
                .lines()
                .find(|line| !line.contains("Cloning into"))
                .unwrap_or_default();
            got.stdout = until_the_cut(first, "error: '");
            got.events.clear();
        },
    );
    assert!(out.stdout.contains("error: '"), "{out:?}");
}

/// Plants a plugin `acme` outside the data root and installs it.
fn install_acme(h: &Home, extra: &str, files: &[(&str, &str)]) {
    let folder = h._dir.path().join("snap").join("home").join("acme");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(
        folder.join("careerbrew-plugin.yaml"),
        format!("name: acme\nversion: '1'\n{extra}"),
    )
    .unwrap();
    for (name, text) in files {
        let path = folder.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    let source = h.home.join("acme").to_str().unwrap().to_owned();
    prepare(h, &["plugin", "add", &source]);
}

fn sealed(path: &std::path::Path) -> bool {
    let bytes = std::fs::read(path).unwrap();
    bytes.starts_with(b"gAAAAA") || bytes.starts_with(b"CBV1\n")
}

/// Without the right key or a readable lock, `plugin remove` changes nothing.
#[test]
fn removal_refuses_before_a_write_when_the_lock_cannot_be_used() {
    for case in ["missing key", "wrong key", "damaged lock"] {
        let h = home();
        install_acme(&h, "", &[]);
        let saved = h._dir.path().join("snap");
        // Start each invocation without the successful install's events.
        std::fs::remove_file(saved.join("data/logs/events.jsonl")).unwrap();
        let live = h.home.parent().unwrap();
        let key = saved.join(std::path::Path::new(&h.key).strip_prefix(live).unwrap());
        let lock = saved.join("data/plugins.lock.json");
        assert!(sealed(&lock), "{case}");
        match case {
            "missing key" => std::fs::remove_file(&key).unwrap(),
            "wrong key" => std::fs::write(&key, format!("{}=\n", "A".repeat(43))).unwrap(),
            _ => {
                let mut bytes = std::fs::read(&lock).unwrap();
                bytes.truncate(bytes.len() / 2);
                std::fs::write(&lock, bytes).unwrap();
            }
        }
        let before = std::fs::read(&lock).unwrap();
        common::assert_refused_unwritten(&h, &["plugin", "remove", "acme"], case);
        if case == "missing key" {
            for args in [
                &["plugin", "refresh"][..],
                &["plugin", "update", "acme", "v2"],
                &["settings", "team", "crew"],
            ] {
                common::assert_refused_unwritten(&h, args, case);
            }
        }
        assert_eq!(
            std::fs::read(h.data.join("plugins.lock.json")).unwrap(),
            before
        );
        assert!(h.data.join("plugins/acme").is_dir(), "{case}");
    }
}
