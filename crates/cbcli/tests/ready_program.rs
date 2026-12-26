//! A machine with no Python and no Rust installs the released program (#2251):
//! a clean install, an update from a Python install, a wrong checksum, and the
//! way back. The release is a `file://` folder that holds the program built for
//! this test run, and the home folder is made up.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const TAG: &str = "v9.9.9";
/// No uv and no rustc live here, on the runners or on a developer's Mac.
const SYSTEM: &str = "/usr/bin:/bin:/usr/sbin:/sbin";

struct Machine {
    _temp: tempfile::TempDir,
    checkout: PathBuf,
    home: PathBuf,
    fake: PathBuf,
    releases: PathBuf,
}

fn triple() -> Option<&'static str> {
    if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        Some("x86_64-unknown-linux-gnu")
    } else if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        Some("aarch64-apple-darwin")
    } else {
        None
    }
}

fn ok(command: &mut Command) -> String {
    let done = command.output().unwrap();
    assert!(done.status.success(), "{command:?}\n{}", text(&done));
    String::from_utf8_lossy(&done.stdout).into_owned()
}

fn text(done: &Output) -> String {
    format!(
        "exit {:?}\n{}{}",
        done.status.code(),
        String::from_utf8_lossy(&done.stdout),
        String::from_utf8_lossy(&done.stderr)
    )
}

fn script(path: &Path, body: &str) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::write(path, format!("#!/bin/sh\n{body}\n")).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

/// A checkout of the tracked files, tagged as a release, and that release.
fn machine() -> Machine {
    let source = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap();
    let temp = tempfile::tempdir().unwrap();
    let base = temp.path().canonicalize().unwrap();
    let checkout = base.join("careerbrew");
    let listed = ok(Command::new("git")
        .args(["ls-files", "-z"])
        .current_dir(&source));
    for file in listed.split('\0').filter(|file| !file.is_empty()) {
        let from = source.join(file);
        let to = checkout.join(file);
        std::fs::create_dir_all(to.parent().unwrap()).unwrap();
        match std::fs::read_link(&from) {
            Ok(link) => std::os::unix::fs::symlink(link, &to).unwrap(),
            // A file deleted but not yet staged is still listed.
            Err(_) if !from.exists() => {}
            Err(_) => {
                std::fs::copy(&from, &to).unwrap();
            }
        }
    }
    // The daily update refreshes only a branch that has an upstream.
    let origin = base.join("origin.git");
    ok(Command::new("git")
        .args(["init", "-q", "--bare"])
        .arg(&origin));
    let machine = Machine {
        home: base.join("home"),
        fake: base.join("fake"),
        releases: base.join("releases"),
        checkout,
        _temp: temp,
    };
    std::fs::create_dir_all(&machine.home).unwrap();
    std::fs::create_dir_all(&machine.fake).unwrap();
    // Any use of Python fails the run.
    for name in ["python", "python3"] {
        script(&machine.fake.join(name), "echo 'python ran' >&2; exit 97");
    }
    for args in [
        &["init", "-q"][..],
        &["add", "-A"],
        &["commit", "-q", "-m", "release"],
        &["tag", TAG],
    ] {
        ok(machine
            .command("git")
            .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
            .args(["-c", "core.hooksPath=/dev/null"])
            .args(args));
    }
    ok(machine
        .command("git")
        .args(["remote", "add", "origin"])
        .arg(&origin));
    ok(machine
        .command("git")
        .args(["-c", "core.hooksPath=/dev/null"])
        .args(["push", "-q", "-u", "origin", "HEAD"]));
    machine.publish(TAG);
    machine
}

impl Machine {
    fn command(&self, program: impl AsRef<std::ffi::OsStr>) -> Command {
        let mut command = Command::new(program);
        command
            .current_dir(&self.checkout)
            .env_clear()
            .env("HOME", &self.home)
            .env("PATH", format!("{}:{SYSTEM}", self.fake.display()))
            .env(
                "CAREERBREW_RELEASE_URL",
                format!("file://{}", self.releases.display()),
            )
            .env("CAREERBREW_TEST_RELEASE", "1")
            .env("TMPDIR", std::env::temp_dir())
            .env("DO_NOT_TRACK", "1");
        command
    }

    fn publish(&self, tag: &str) {
        let out = self.releases.join(tag);
        let files = self.releases.join("files");
        std::fs::create_dir_all(&out).unwrap();
        std::fs::create_dir_all(&files).unwrap();
        std::fs::copy(
            env!("CARGO_BIN_EXE_careerbrew-native"),
            files.join("careerbrew-native"),
        )
        .unwrap();
        let file = format!("careerbrew-{}.tar.gz", triple().unwrap());
        ok(Command::new("tar")
            .arg("-czf")
            .arg(out.join(&file))
            .arg("-C")
            .arg(&files)
            .arg("."));
        let sum = ok(Command::new("shasum")
            .args(["-a", "256", &file])
            .current_dir(&out));
        std::fs::write(out.join(format!("{file}.sha256")), sum).unwrap();
    }

    fn install(&self) {
        let done = self
            .command("bash")
            .args(["scripts/install.sh", "--role", "personal"])
            .output()
            .unwrap();
        assert!(done.status.success(), "{}", text(&done));
    }

    fn launcher(&self) -> PathBuf {
        self.home.join(".local/bin/careerbrew")
    }

    fn careerbrew(&self, args: &[&str]) -> String {
        let done = self.command(self.launcher()).args(args).output().unwrap();
        let all = text(&done);
        assert!(done.status.success(), "careerbrew {args:?}\n{all}");
        assert!(
            !all.contains("native: unsupported") && !all.contains("python ran"),
            "{all}"
        );
        String::from_utf8_lossy(&done.stdout).into_owned()
    }

    fn works_without_python(&self) {
        assert!(std::fs::read_to_string(self.launcher())
            .unwrap()
            .contains("\nmode=native\n"));
        assert_eq!(
            self.careerbrew(&["--version"]).trim(),
            format!("careerbrew {}", careerbrew_cli::events::version())
        );
        self.careerbrew(&["day", "next"]);
    }
}

#[test]
fn a_clean_install_needs_no_python_and_no_rust() {
    if triple().is_none() {
        return;
    }
    let machine = machine();
    machine.install();
    machine.works_without_python();
    assert_eq!(
        std::fs::read_to_string(
            machine
                .checkout
                .join("target/release/careerbrew-native.release")
        )
        .unwrap(),
        format!("{TAG}\n")
    );
    // The daily update keeps the download and runs no uv.
    let update = machine.careerbrew(&["day", "start", "--update-only", "--json"]);
    assert!(!update.contains("\"dependencies\""), "{update}");
    assert!(
        update.contains("{\"check\": \"native program\", \"ok\": true}"),
        "{update}"
    );
}

#[test]
fn an_update_from_a_python_install_switches_to_the_program() {
    if triple().is_none() {
        return;
    }
    let machine = machine();
    ok(machine.command("bash").arg("scripts/install-launcher.sh"));
    assert!(std::fs::read_to_string(machine.launcher())
        .unwrap()
        .contains("\nmode=python\n"));
    machine.install();
    machine.works_without_python();
}

#[test]
fn a_wrong_checksum_installs_nothing() {
    let Some(triple) = triple() else {
        return;
    };
    let machine = machine();
    let sum = machine
        .releases
        .join(TAG)
        .join(format!("careerbrew-{triple}.tar.gz.sha256"));
    std::fs::write(
        sum,
        format!("{}  careerbrew-{triple}.tar.gz\n", "0".repeat(64)),
    )
    .unwrap();
    let done = machine
        .command("bash")
        .arg("scripts/native-program.sh")
        .output()
        .unwrap();
    assert_eq!(done.status.code(), Some(1), "{}", text(&done));
    assert!(text(&done).contains("checksum"), "{}", text(&done));
    assert!(!machine
        .checkout
        .join("target/release/careerbrew-native")
        .exists());
}

#[test]
fn the_way_back_starts_python_again() {
    if triple().is_none() {
        return;
    }
    let machine = machine();
    machine.install();
    ok(machine
        .command("bash")
        .args(["scripts/install-launcher.sh", "--python"]));
    script(&machine.fake.join("uv"), "printf 'uv %s\\n' \"$*\"");
    let done = machine
        .command(machine.launcher())
        .args(["day", "next"])
        .output()
        .unwrap();
    assert!(
        String::from_utf8_lossy(&done.stdout).contains("careerbrew day next"),
        "{}",
        text(&done)
    );
}

/// A machine with a downloaded program. The daily update pulls with `--no-tags`,
/// so the script fetches the new release's tag itself. A build without Rust
/// then keeps the download, and the check accepts it.
#[test]
fn a_newer_release_is_downloaded_and_the_program_is_kept() {
    if triple().is_none() {
        return;
    }
    let machine = machine();
    machine.install();
    let newer = "v9.9.10";
    for args in [
        &["tag", newer][..],
        &["push", "-q", "origin", newer],
        &["tag", "-d", newer],
    ] {
        ok(machine
            .command("git")
            .args(["-c", "core.hooksPath=/dev/null"])
            .args(args));
    }
    machine.publish(newer);
    ok(machine.command("bash").arg("scripts/native-program.sh"));
    let marker = machine
        .checkout
        .join("target/release/careerbrew-native.release");
    assert_eq!(
        std::fs::read_to_string(&marker).unwrap(),
        format!("{newer}\n")
    );
    // A machine with uv and no Rust.
    script(&machine.fake.join("uv"), "exit 0");
    let done = machine
        .command("bash")
        .arg("scripts/build-native.sh")
        .output()
        .unwrap();
    assert_eq!(done.status.code(), Some(3), "{}", text(&done));
    ok(machine
        .command("bash")
        .args(["scripts/build-native.sh", "--check"]));
    std::fs::remove_file(machine.fake.join("uv")).unwrap();
    machine.works_without_python();
}

#[test]
fn a_corporate_machine_downloads_only_after_a_yes() {
    if triple().is_none() {
        return;
    }
    let machine = machine();
    let get = || {
        machine
            .command("bash")
            .arg("scripts/native-program.sh")
            .env("CAREERBREW_MACHINE_ROLE", "corporate")
            .output()
            .unwrap()
    };
    let program = machine.checkout.join("target/release/careerbrew-native");
    let done = get();
    assert!(!done.status.success(), "{}", text(&done));
    assert!(text(&done).contains("allowDownload"), "{}", text(&done));
    assert!(!program.exists());
    ok(machine
        .command("git")
        .args(["config", "careerbrew.allowDownload", "true"]));
    let done = get();
    assert!(done.status.success(), "{}", text(&done));
    assert!(program.exists());
}
