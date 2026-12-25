//! #2244: the program builds and starts from a checkout without `src/` and
//! `pyproject.toml`, the two Python inputs that go away.

use std::path::Path;
use std::process::Command;

fn output(command: &mut Command) -> String {
    let done = command.output().unwrap();
    assert!(
        done.status.success(),
        "{command:?}\n{}",
        String::from_utf8_lossy(&done.stderr)
    );
    String::from_utf8(done.stdout).unwrap()
}

#[test]
fn the_program_builds_and_starts_without_the_python_sources() {
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let scratch = tempfile::tempdir().unwrap();
    let copy = scratch.path().canonicalize().unwrap();
    let tracked = output(
        Command::new("git")
            .current_dir(&repo)
            .args(["ls-files", "-z"]),
    );
    for name in tracked.split_terminator('\0') {
        if name.starts_with("src/") || name == "pyproject.toml" {
            continue;
        }
        let target = copy.join(name);
        std::fs::create_dir_all(target.parent().unwrap()).unwrap();
        std::fs::copy(repo.join(name), target).unwrap();
    }
    assert!(!copy.join("src").exists());
    // Its own target folder: the other tests run the program of the real one.
    output(
        Command::new(env!("CARGO"))
            .current_dir(&copy)
            .env("CARGO_TARGET_DIR", copy.join("target"))
            .env("CARGO_PROFILE_DEV_DEBUG", "0")
            .args(["build", "--locked", "-p", "careerbrew-cli"])
            .args(["--bin", "careerbrew-native"]),
    );
    let program = copy.join("target/debug/careerbrew-native");
    let run = |arg: &str| output(Command::new(&program).env_clear().arg(arg));
    assert_eq!(
        run("--version"),
        format!("careerbrew {}\n", env!("CARGO_PKG_VERSION"))
    );
    assert_eq!(run("where"), format!("{}\n", copy.display()));
}
