//! Direct gate calls share the machine queue, including calls outside agent shells.
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::Path,
    process::{Command, Output, Stdio},
    time::Duration,
};
use tempfile::tempdir;
use wait_timeout::ChildExt;

// A hang guard, not a speed check: a loaded runner needs the room.
const HANG_GUARD: Duration = Duration::from_secs(60);

fn root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap()
}

fn executable(file: &Path, body: &str) {
    fs::write(file, body).unwrap();
    fs::set_permissions(file, fs::Permissions::from_mode(0o755)).unwrap();
}

/// Run a scratch copy of a gate script with a clean environment.
fn gate(home: &Path, entry: &Path) -> Command {
    let mut command = Command::new(entry);
    command
        .current_dir(home)
        .env_clear()
        .env("PATH", format!("{}:/usr/bin:/bin", home.display()))
        .env("HOME", home);
    command
}

fn run(command: &mut Command) -> Output {
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    if child.wait_timeout(HANG_GUARD).unwrap().is_none() {
        child.kill().unwrap();
        child.wait().unwrap();
        panic!("timeout running {command:?}");
    }
    child.wait_with_output().unwrap()
}

#[test]
fn gate_queue() {
    // Each script stops at a cheap, fixed error before any real gate work.
    for (name, args, error) in [
        ("check", &["fast"][..], "web/node_modules is missing"),
        ("e2e", &[][..], "no tests/e2e"),
    ] {
        for queue in ["available", "held", "absent"] {
            let dir = tempdir().unwrap();
            let home = dir.path();
            fs::create_dir(home.join("gate scripts")).unwrap();
            let entry = home.join(format!("gate scripts/{name}.sh"));
            fs::copy(root().join(format!("scripts/{name}.sh")), &entry).unwrap();
            fs::create_dir(home.join("web")).unwrap();
            fs::write(home.join("web/package.json"), "").unwrap();
            let log = home.join("calls");
            if queue != "absent" {
                // With no arguments heavy-run prints its usage, like the real one:
                // the scripts read it to see --browser.
                executable(
                    &home.join("heavy-run"),
                    r#"#!/bin/sh
[ $# -gt 0 ] || { echo "Usage: heavy-run [--browser] <command...>" >&2; exit 2; }
printf "%s\n" "$@" >> "$QUEUE_LOG"
export HEAVY_RUN_HELD=1
[ "$1" != --browser ] || shift
exec "$@"
"#,
                );
            }
            let mut command = gate(home, &entry);
            command.args(args).env("QUEUE_LOG", &log);
            if queue == "held" {
                command.env("HEAVY_RUN_HELD", "1");
            }
            let out = run(&mut command);
            assert_eq!(out.status.code(), Some(1), "{name} {queue}: {out:?}");
            assert!(
                String::from_utf8_lossy(&out.stderr).contains(error),
                "{name} {queue}: {out:?}"
            );
            if queue == "available" {
                // The e2e script starts browsers, so it queues as a browser run.
                // The fast gate starts none.
                let mut expected = Vec::new();
                if name == "e2e" {
                    expected.push("--browser");
                }
                expected.push(entry.to_str().unwrap());
                expected.extend(args);
                let calls = fs::read_to_string(&log).unwrap();
                assert_eq!(calls.lines().collect::<Vec<_>>(), expected, "{name}");
            } else {
                assert!(!log.exists(), "{name} {queue}");
            }
        }
    }
}

#[test]
fn gate_queries_skip_queue() {
    for (script, args, output) in [
        ("check", &["inputs", "unit"][..], "unit\t"),
        ("check", &["--help"][..], "Usage"),
        ("e2e", &["--help"][..], "Usage"),
    ] {
        let dir = tempdir().unwrap();
        let home = dir.path();
        executable(&home.join("heavy-run"), "#!/bin/sh\nexit 78\n");
        // A scratch copy, so a broken --help cannot launch the real gate.
        fs::create_dir(home.join("scripts")).unwrap();
        let entry = home.join(format!("scripts/{script}.sh"));
        fs::copy(root().join(format!("scripts/{script}.sh")), &entry).unwrap();
        let out = run(gate(home, &entry).args(args));
        assert!(out.status.success(), "{script} {args:?}: {out:?}");
        assert!(
            String::from_utf8_lossy(&out.stdout).contains(output),
            "{script} {args:?}: {out:?}"
        );
    }
}
