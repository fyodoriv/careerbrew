//! #2244: the program compiles and starts in a checkout without `src/` and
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
fn the_program_compiles_and_starts_without_the_python_sources() {
    use std::io::Write;
    let start = std::time::Instant::now();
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
    assert!(!copy.join("pyproject.toml").exists());
    let copied = start.elapsed();
    // A check resolves every embedded file without a second full build.
    output(
        Command::new(env!("CARGO"))
            .current_dir(&copy)
            .env("CARGO_TARGET_DIR", copy.join("target"))
            // Nothing runs from this check. Skip optimizing build dependencies.
            .args(["--config", r#"profile.dev.package."*".opt-level=0"#])
            .args(["check", "--locked", "-p", "careerbrew-cli"]),
    );
    // The program of this build, where a build in the copy puts it.
    let checked = start.elapsed();
    let program = copy.join("target/release/careerbrew-native");
    std::fs::create_dir_all(program.parent().unwrap()).unwrap();
    std::fs::copy(env!("CARGO_BIN_EXE_careerbrew-native"), &program).unwrap();
    let run = |arg: &str| output(Command::new(&program).env_clear().arg(arg));
    assert_eq!(
        run("--version"),
        format!("careerbrew {}\n", careerbrew_cli::events::version())
    );
    assert_eq!(run("where"), format!("{}\n", copy.display()));
    writeln!(
        std::io::stderr(),
        "checkout copy={copied:?} check={:?} start={:?}",
        checked - copied,
        start.elapsed() - checked
    )
    .unwrap();
}
