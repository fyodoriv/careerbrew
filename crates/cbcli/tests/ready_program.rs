//! A machine with no Python and no Rust installs the released program (#2251):
//! a clean install, an update from a Python install, a wrong checksum, and the
//! way back. The release is a `file://` folder that holds the program built for
//! this test run, and the home folder is made up.

mod common;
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
    checkout_machine(true)
}

fn checkout_machine(python_project: bool) -> Machine {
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
        if !python_project
            && (matches!(file, "pyproject.toml" | "uv.lock")
                || file.starts_with("src/careerbrew/")
                || file.starts_with(".venv/"))
        {
            continue;
        }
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
    if python_project && !checkout.join("pyproject.toml").exists() {
        std::fs::write(
            checkout.join("pyproject.toml"),
            "[project]\nname = 'careerbrew'\n",
        )
        .unwrap();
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
        script(
            &machine.fake.join(name),
            "echo \"$0 $*\" >>\"$HOME/python-calls\"; echo 'python ran' >&2; exit 97",
        );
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
        // The remote is local and temporary. Skip delta searches on the first push.
        .args(["-c", "pack.window=0", "-c", "pack.compression=1"])
        .args(["push", "-q", "-u", "origin", "HEAD"]));
    machine.publish(TAG);
    machine
}

fn write_checksum(out: &Path, file: &str) {
    use sha2::{Digest, Sha256};
    let mut hash = Sha256::new();
    std::io::copy(&mut std::fs::File::open(out.join(file)).unwrap(), &mut hash).unwrap();
    std::fs::write(
        out.join(format!("{file}.sha256")),
        format!("{:x}  {file}\n", hash.finalize()),
    )
    .unwrap();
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
        // Use fast gzip for the test binary. Keep the real archive and checksum.
        let mut tar = Command::new("tar");
        if cfg!(target_os = "linux") {
            tar.args(["--use-compress-program=gzip -1", "-cf"]);
        } else {
            tar.arg("-czf");
        }
        ok(tar.arg(out.join(&file)).arg("-C").arg(&files).arg("."));
        write_checksum(&out, &file);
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
    machine.install();
    let old = std::fs::read_to_string(machine.launcher()).unwrap();
    assert!(old.contains("\nmode=native\nchosen=no\n"));
    std::fs::write(
        machine.launcher(),
        old.replace("mode=native", "mode=python"),
    )
    .unwrap();
    refresh(&machine);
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
fn an_explicit_rollback_sets_the_legacy_launcher_mode() {
    if triple().is_none() {
        return;
    }
    let machine = machine();
    machine.install();
    assert!(std::fs::read_to_string(machine.launcher())
        .unwrap()
        .contains("\nmode=native\n"));
    ok(machine
        .command("bash")
        .args(["scripts/install-launcher.sh", "--python"]));
    machine.install();
    let start = || {
        machine
            .command(machine.launcher())
            .arg("--version")
            .output()
            .unwrap()
    };
    let done = start();
    assert!(done.status.success(), "{}", text(&done));
    assert_eq!(
        String::from_utf8_lossy(&done.stdout).trim(),
        format!("careerbrew {}", careerbrew_cli::events::version())
    );
    assert_eq!(
        done.stderr,
        b"Python mode needs uv and the careerbrew Python package. Using Rust for this run.\n"
    );
    refresh(&machine);
    let launcher = std::fs::read_to_string(machine.launcher()).unwrap();
    assert!(launcher.contains("\nmode=python\nchosen=yes\n"));
    script(&machine.fake.join("uv"), "echo chosen-mode");
    let package = machine.checkout.join("src/careerbrew");
    std::fs::create_dir_all(&package).unwrap();
    assert_eq!(start().stdout, b"chosen-mode\n");
    std::fs::rename(&package, machine.checkout.join("unavailable")).unwrap();
    assert_eq!(start().stderr, done.stderr);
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

/// The installer asks which machine this is before it gets the program (#2251).
/// `script` gives it the terminal it needs to ask.
#[test]
fn the_installer_asks_for_the_role_before_it_downloads() {
    use std::io::Write;
    if triple().is_none() {
        return;
    }
    let machine = machine();
    let shown = machine.fake.join("terminal.txt");
    let mut command = machine.command("script");
    if cfg!(target_os = "macos") {
        command.args(["-q", "/dev/null", "bash", "scripts/install.sh"]);
    } else {
        command.args(["-e", "-q", "-c", "bash scripts/install.sh", "/dev/null"]);
    }
    let out = std::fs::File::create(&shown).unwrap();
    let mut child = command
        .stdin(std::process::Stdio::piped())
        .stdout(out.try_clone().unwrap())
        .stderr(out)
        .spawn()
        .unwrap();
    // Held open until the installer ends: `script` stops at the end of its input.
    let mut typed = child.stdin.take().unwrap();
    typed.write_all(b"corporate\n").unwrap();
    let status = child.wait().unwrap();
    drop(typed);
    let shown = std::fs::read_to_string(shown).unwrap();
    assert!(!status.success(), "{shown}");
    assert!(shown.contains("Which machine is this?"), "{shown}");
    assert!(shown.contains("allowDownload"), "{shown}");
    assert!(!machine
        .checkout
        .join("target/release/careerbrew-native")
        .exists());
}

/// Several releases can come before one build ends, so the newest ones can be without files.
#[test]
fn releases_without_files_do_not_hide_an_older_one() {
    if triple().is_none() {
        return;
    }
    let machine = machine();
    for newer in ["v9.9.1", "v9.9.2", "v9.9.3", "v9.9.4"] {
        ok(machine.command("git").args(["tag", newer]));
    }
    let done = machine
        .command("bash")
        .arg("scripts/native-program.sh")
        .output()
        .unwrap();
    assert!(done.status.success(), "{}", text(&done));
    let marker = machine
        .checkout
        .join("target/release/careerbrew-native.release");
    assert_eq!(std::fs::read_to_string(marker).unwrap(), format!("{TAG}\n"));
}

/// A program built from a commit of main that no release holds yet is the newer one.
#[test]
fn an_older_release_does_not_replace_a_program_built_here() {
    if triple().is_none() {
        return;
    }
    let machine = machine();
    ok(machine
        .command("git")
        .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
        .args(["-c", "core.hooksPath=/dev/null"])
        .args(["commit", "-q", "--allow-empty", "-m", "after the release"]));
    ok(machine
        .command("git")
        .args(["-c", "core.hooksPath=/dev/null"])
        .args(["push", "-q", "origin", "HEAD:main"]));
    let head = ok(machine.command("git").args(["rev-parse", "HEAD"]));
    let release = machine.checkout.join("target/release");
    std::fs::create_dir_all(&release).unwrap();
    let program = release.join("careerbrew-native");
    script(&program, "echo built-here");
    std::fs::write(release.join("careerbrew-native.commit"), head).unwrap();
    let done = machine
        .command("bash")
        .arg("scripts/native-program.sh")
        .output()
        .unwrap();
    assert_eq!(done.status.code(), Some(3), "{}", text(&done));
    assert!(std::fs::read_to_string(&program)
        .unwrap()
        .contains("built-here"));
}

#[test]
fn a_personal_machine_file_allows_the_download() {
    if triple().is_none() {
        return;
    }
    let machine = machine();
    let data = machine.checkout.join("private");
    std::fs::create_dir_all(&data).unwrap();
    std::fs::write(data.join("machine.yaml"), "role: personal\nlabel: sample\n").unwrap();
    ok(machine.command("bash").arg("scripts/native-program.sh"));
    assert!(machine
        .checkout
        .join("target/release/careerbrew-native")
        .exists());
}

#[test]
fn a_corporate_machine_downloads_only_after_a_yes() {
    if triple().is_none() {
        return;
    }
    let machine = machine();
    let stale = machine.checkout.join(".venv/bin");
    std::fs::create_dir_all(&stale).unwrap();
    script(
        &stale.join("careerbrew"),
        "touch stale-call; echo 'role: personal'",
    );
    let get = || {
        machine
            .command("bash")
            .arg("scripts/native-program.sh")
            .env("CAREERBREW_MACHINE_ROLE", "corporate")
            .output()
            .unwrap()
    };
    let program = machine.checkout.join("target/release/careerbrew-native");
    // The role of the machine file counts when the installer names none.
    let data = machine.checkout.join("private");
    std::fs::create_dir_all(&data).unwrap();
    std::fs::write(data.join("machine.yaml"), "role: corporate\n").unwrap();
    let done = machine
        .command("bash")
        .arg("scripts/native-program.sh")
        .output()
        .unwrap();
    assert!(!done.status.success(), "{}", text(&done));
    assert!(text(&done).contains("allowDownload"), "{}", text(&done));
    assert!(!machine.checkout.join("stale-call").exists());
    assert!(!program.exists());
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

/// A program that answers `--version`, as a build here leaves it.
fn built_here(machine: &Machine) -> PathBuf {
    let release = machine.checkout.join("target/release");
    std::fs::create_dir_all(&release).unwrap();
    let program = release.join("careerbrew-native");
    script(&program, "echo built-here");
    program
}

/// A release tagged on a commit of the given time.
fn release_at(machine: &Machine, tag: &str, time: &str) {
    ok(machine
        .command("git")
        .env("GIT_COMMITTER_DATE", time)
        .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
        .args(["-c", "core.hooksPath=/dev/null"])
        .args(["commit", "-q", "--allow-empty", "-m", tag]));
    ok(machine.command("git").args(["tag", tag]));
    machine.publish(tag);
}

/// A commit that is not on main is in no release. A release made after the
/// build still replaces it.
#[test]
fn a_build_from_a_branch_does_not_block_later_releases() {
    if triple().is_none() {
        return;
    }
    let machine = machine();
    let branch = ok(machine
        .command("git")
        .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
        .args(["commit-tree", "HEAD^{tree}", "-p", "HEAD", "-m", "branch"]));
    let program = built_here(&machine);
    std::fs::write(program.with_extension("commit"), branch).unwrap();
    release_at(&machine, "v9.9.10", "2099-01-01T00:00:00Z");
    ok(machine.command("bash").arg("scripts/native-program.sh"));
    assert_eq!(
        std::fs::read_to_string(program.with_extension("release")).unwrap(),
        "v9.9.10\n"
    );
}

/// A build that saved no commit is kept against a release made before it.
#[test]
fn a_build_without_a_commit_file_is_not_replaced_by_an_older_release() {
    if triple().is_none() {
        return;
    }
    let machine = machine();
    let program = built_here(&machine);
    let done = machine
        .command("bash")
        .arg("scripts/native-program.sh")
        .output()
        .unwrap();
    assert_eq!(done.status.code(), Some(3), "{}", text(&done));
    assert!(std::fs::read_to_string(&program)
        .unwrap()
        .contains("built-here"));
}

/// No program can read a sealed role, so the answer names that, not a
/// corporate machine.
#[test]
fn a_sealed_machine_file_is_not_called_corporate() {
    if triple().is_none() {
        return;
    }
    let machine = machine();
    let stale = machine.checkout.join(".venv/bin");
    std::fs::create_dir_all(&stale).unwrap();
    script(
        &stale.join("careerbrew"),
        "touch stale-call; echo 'role: personal'",
    );
    let data = machine.checkout.join("private");
    std::fs::create_dir_all(&data).unwrap();
    for contents in [
        "sealed bytes\n",
        "role: personal\nrole: corporate\n",
        "role: personal\n\"role\": corporate\n",
    ] {
        std::fs::write(data.join("machine.yaml"), contents).unwrap();
        let done = machine
            .command("bash")
            .arg("scripts/native-program.sh")
            .output()
            .unwrap();
        assert!(!done.status.success(), "{}", text(&done));
        assert!(text(&done).contains("cannot be read"), "{}", text(&done));
        assert!(!machine.checkout.join("stale-call").exists());
        assert!(text(&done).contains("--role personal"), "{}", text(&done));
        assert!(
            !text(&done).contains("a corporate machine takes"),
            "{}",
            text(&done)
        );
        assert!(!machine
            .checkout
            .join("target/release/careerbrew-native")
            .exists());
    }
}

#[test]
fn a_bad_or_missing_download_keeps_the_program_there_is() {
    let Some(triple) = triple() else {
        return;
    };
    let machine = machine();
    machine.install();
    let program = machine.checkout.join("target/release/careerbrew-native");
    let before = std::fs::read(&program).unwrap();
    let kept = || {
        assert_eq!(std::fs::read(&program).unwrap(), before);
        assert_eq!(
            std::fs::read_to_string(program.with_extension("release")).unwrap(),
            format!("{TAG}\n")
        );
    };
    release_at(&machine, "v9.9.10", "2099-01-01T00:00:00Z");
    let file = format!("careerbrew-{triple}.tar.gz");
    std::fs::write(
        machine
            .releases
            .join("v9.9.10")
            .join(format!("{file}.sha256")),
        format!("{}  {file}\n", "0".repeat(64)),
    )
    .unwrap();
    let get = || {
        machine
            .command("bash")
            .arg("scripts/native-program.sh")
            .output()
            .unwrap()
    };
    let done = get();
    assert_eq!(done.status.code(), Some(1), "{}", text(&done));
    assert!(text(&done).contains("checksum"), "{}", text(&done));
    kept();
    // The download fails, and no older release stands in for it.
    ok(machine.command("git").args(["tag", "-d", TAG]));
    std::fs::remove_dir_all(&machine.releases).unwrap();
    let done = get();
    assert_eq!(done.status.code(), Some(1), "{}", text(&done));
    assert!(text(&done).contains("stays"), "{}", text(&done));
    kept();
    machine.works_without_python();
}

fn installed_machine_with_web_pages() -> Machine {
    let machine = checkout_machine(false);
    script(&machine.fake.join("node"), "echo v22.13.0");
    script(
        &machine.fake.join("npm"),
        r#"set -eu
if [ "$1" = ci ]; then
  for dep in remark-parse unified; do
    mkdir -p "node_modules/$dep"
    echo '{}' > "node_modules/$dep/package.json"
  done
else
  while [ "$1" != --outDir ]; do shift; done
  mkdir -p "$2"
  echo synthetic > "$2/index.html"
fi"#,
    );
    machine.install();
    machine
}

// Intentional difference from Python: the optional repair reports stale
// even though the installed program can still finish the day.
#[test]
fn a_blocked_release_is_not_cached_as_a_success() {
    if triple().is_none() {
        return;
    }
    let machine = installed_machine_with_web_pages();
    // Offline with no newer tag is a normal day, even without download permission.
    let offline = machine
        .command("bash")
        .env("CAREERBREW_MACHINE_ROLE", "corporate")
        .env("GIT_ALLOW_PROTOCOL", "none")
        .arg("scripts/native-program.sh")
        .output()
        .unwrap();
    assert!(offline.status.success(), "{}", text(&offline));
    assert!(offline.stderr.is_empty(), "{}", text(&offline));
    assert!(offline.stdout.is_empty(), "{}", text(&offline));
    let newer = "v9.9.10";
    ok(machine.command("git").args(["tag", newer]));
    let marker = machine
        .checkout
        .join("target/release/careerbrew-native.release");
    let update = || {
        let out = machine.careerbrew(&["update", "--json"]);
        serde_json::from_str::<serde_json::Value>(&out).unwrap()
    };
    let blocked = update();
    assert_eq!(blocked["ok"], true, "{blocked}");
    assert_eq!(blocked["native_up_to_date"], false, "{blocked}");
    let repairs = blocked["repairs"].as_array().unwrap();
    let native = repairs
        .iter()
        .find(|r| r["check"] == "native program")
        .unwrap();
    assert_eq!(native["ok"], false, "{blocked}");
    assert!(
        native["detail"].as_str().unwrap().contains(newer),
        "{blocked}"
    );
    assert!(
        repairs
            .iter()
            .filter(|r| r["check"] != "native program")
            .all(|r| r["ok"] == true),
        "{blocked}"
    );
    assert_eq!(
        std::fs::read_to_string(&marker).unwrap(),
        format!("{TAG}\n")
    );
    assert!(!machine
        .checkout
        .join("private/work/update-success.json")
        .exists());

    // No force flag or clock change. A cached update would skip this download.
    std::fs::rename(machine.releases.join(TAG), machine.releases.join(newer)).unwrap();
    let retried = update();
    assert_eq!(retried["ok"], true, "{retried}");
    assert_eq!(
        std::fs::read_to_string(marker).unwrap(),
        format!("{newer}\n")
    );
}

fn run_installed_doctor(machine: &Machine) -> Output {
    machine
        .command("bash")
        .env(
            "PATH",
            format!(
                "{}:{}:{SYSTEM}",
                machine.launcher().parent().unwrap().display(),
                machine.fake.display()
            ),
        )
        .arg("scripts/doctor.sh")
        .output()
        .unwrap()
}

#[test]
fn doctor_rejects_a_launcher_that_only_answers_where() {
    if triple().is_none() {
        return;
    }
    let machine = installed_machine_with_web_pages();
    // The old launcher knows the checkout but its runtime is gone.
    script(
        &machine.launcher(),
        r#"if [ "$1" = where ]; then pwd; exit 0; fi
echo "synthetic launcher error" >&2
exit 127"#,
    );
    let doctor = run_installed_doctor(&machine);
    let out = text(&doctor);
    assert_eq!(doctor.status.code(), Some(1), "{out}");
    assert!(out.contains("FAIL  the installed careerbrew command cannot start -> fix: scripts/install-launcher.sh --native"), "{out}");
    assert!(out.contains("doctor: 1 check(s) failed"), "{out}");
    assert!(!out.contains("ok    careerbrew command on PATH"), "{out}");
    assert!(!out.contains("doctor: all checks passed"), "{out}");
    assert!(!out.contains("synthetic launcher error"), "{out}");
}

/// A native install skips the checks for Python dependencies even when uv is present.
#[test]
fn doctor_skips_python_checks_for_the_installed_program() {
    if triple().is_none() {
        return;
    }
    let machine = installed_machine_with_web_pages();
    script(
        &machine.fake.join("uv"),
        r#"echo invoked > "$HOME/doctor-uv-call"; exit 1"#,
    );
    let doctor = run_installed_doctor(&machine);
    let out = text(&doctor);
    assert!(doctor.status.success(), "{out}");
    assert!(out.contains("doctor: all checks passed"), "{out}");
    use std::os::unix::fs::PermissionsExt;
    let mode = machine
        .checkout
        .join("private")
        .metadata()
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o700);
    std::fs::remove_dir_all(machine.checkout.join(".metrics")).unwrap();
    assert!(out.contains("ok    git installed"), "{out}");
    assert!(!out.contains("python deps"), "{out}");
    assert!(!machine.home.join("doctor-uv-call").exists(), "{out}");
    let tools = machine.home.join("tools");
    std::fs::create_dir(&tools).unwrap();
    for tool in [
        "git", "bash", "dirname", "grep", "cut", "sed", "awk", "head", "uname", "find", "sort",
        "tr", "date", "cat", "basename", "env", "wc", "readlink", "xargs", "tail", "ls", "stat",
    ] {
        std::os::unix::fs::symlink(Path::new("/usr/bin").join(tool), tools.join(tool)).unwrap();
    }
    let missing = machine
        .command("/bin/bash")
        .env("PATH", tools)
        .args(["scripts/doctor.sh", "--contributor"])
        .output()
        .unwrap();
    let out = text(&missing);
    assert_eq!(missing.status.code(), Some(1), "{out}");
    assert!(
        out.contains("FAIL  .metrics/ missing -> fix: mkdir -p .metrics"),
        "{out}"
    );
    assert!(out.contains("FAIL  gitleaks missing"), "{out}");
    assert!(out.lines().any(|line| line == "FAIL  Node missing or unsupported -> fix: install Node 22.13+ on 22.x, or 23.4+ (brew install node)"),"{out}");
    assert!(!out.contains("python deps"), "{out}");
}

/// The count for "no command needs Python" (#1236): a normal install and the
/// daily refresh after it, on a machine that has uv, run nothing through uv.
#[test]
fn a_normal_install_and_its_refresh_run_nothing_through_uv() {
    if triple().is_none() {
        return;
    }
    let machine = machine();
    let log = machine.fake.join("uv-calls");
    script(
        &machine.fake.join("uv"),
        &format!("echo \"$*\" >>'{}'", log.display()),
    );
    machine.install();
    let calls = || std::fs::read_to_string(&log).unwrap_or_default();
    assert_eq!(calls(), "");
    machine.works_without_python();
    let said = refresh(&machine);
    assert!(!said.contains("\"dependencies\""), "{said}");
    assert_eq!(calls(), "");
}

/// `day start --update-only --json` by the installed program; it must pass.
fn refresh(machine: &Machine) -> String {
    let done = machine
        .command(machine.checkout.join("target/release/careerbrew-native"))
        .args(["day", "start", "--update-only", "--json"])
        .env("CAREERBREW_NATIVE_REPO", &machine.checkout)
        .output()
        .unwrap();
    let said = text(&done);
    assert!(done.status.success(), "{said}");
    assert!(
        said.contains("\"check\": \"plugins\", \"ok\": true"),
        "{said}"
    );
    said
}

/// The new release hands its plugin refresh to Python (exit 64): the refresh
/// then runs it through uv (#2482).
#[test]
fn a_plugin_refresh_that_the_program_hands_over_runs_through_uv() {
    if triple().is_none() {
        return;
    }
    let machine = machine();
    let log = machine.fake.join("uv-calls");
    script(
        &machine.fake.join("uv"),
        &format!("echo \"$*\" >>'{}'", log.display()),
    );
    machine.install();
    // A newer release whose program answers only `--version`.
    let newer = "v9.9.10";
    for args in [&["tag", newer][..], &["push", "-q", "origin", newer]] {
        ok(machine
            .command("git")
            .args(["-c", "core.hooksPath=/dev/null"])
            .args(args));
    }
    machine.publish(newer);
    let files = machine.releases.join("files");
    script(
        &files.join("careerbrew-native"),
        "[ \"$1\" = --version ] && exit 0\nexit 64",
    );
    let file = format!("careerbrew-{}.tar.gz", triple().unwrap());
    let out = machine.releases.join(newer);
    ok(Command::new("tar")
        .arg("-czf")
        .arg(out.join(&file))
        .arg("-C")
        .arg(&files)
        .arg("."));
    write_checksum(&out, &file);
    refresh(&machine);
    assert_eq!(
        std::fs::read_to_string(log).unwrap(),
        "run careerbrew plugin refresh\n"
    );
}

#[test]
fn an_interrupted_download_never_falls_back_to_an_older_archive() {
    if triple().is_none() {
        return;
    }
    let machine = machine();
    ok(machine.command("git").args(["tag", "v9.9.10"]));
    // The rename succeeded, but only the previous release is reachable.
    let program = machine.checkout.join("target/release/careerbrew-native");
    std::fs::create_dir_all(program.parent().unwrap()).unwrap();
    script(&program, "echo 'careerbrew 9.9.10'");
    let marker = program.with_extension("release");
    std::fs::write(&marker, "unfinished\n").unwrap();
    let before = std::fs::read(&program).unwrap();
    ok(machine
        .command("git")
        .args(["config", "careerbrew.allowDownload", "true"]));
    let done = machine
        .command("bash")
        .env("CAREERBREW_MACHINE_ROLE", "corporate")
        .arg("scripts/native-program.sh")
        .output()
        .unwrap();
    let out = text(&done);
    assert_eq!(done.status.code(), Some(1), "{out}");
    assert!(out.contains("Download interrupted. Keeping the working program until the newer release is available."), "{out}");
    assert!(!out.contains("downloaded v"), "{out}");
    assert_eq!(std::fs::read(&program).unwrap(), before);
    assert_eq!(std::fs::read_to_string(marker).unwrap(), "unfinished\n");
}

/// A run that stops after the program is in place and before its release is
/// written down fetches the release again (#2518).
#[test]
fn a_download_that_stops_halfway_is_fetched_again() {
    if triple().is_none() {
        return;
    }
    let machine = machine();
    let mv = machine.fake.join("mv");
    script(
        &mv,
        "/bin/mv \"$@\"\ncase \"$*\" in *target/release/careerbrew-native) kill -9 $PPID ;; esac",
    );
    let get = || {
        machine
            .command("bash")
            .arg("scripts/native-program.sh")
            .output()
            .unwrap()
    };
    let done = get();
    assert!(!done.status.success(), "{}", text(&done));
    assert!(machine
        .checkout
        .join("target/release/careerbrew-native")
        .exists());
    std::fs::remove_file(mv).unwrap();
    // Newer than every release, as a program built here would be: only the
    // marker can say that it is a download.
    std::fs::File::options()
        .write(true)
        .open(machine.checkout.join("target/release/careerbrew-native"))
        .unwrap()
        .set_modified(std::time::SystemTime::now() + std::time::Duration::from_secs(86_400))
        .unwrap();
    let done = get();
    assert!(done.status.success(), "{}", text(&done));
    assert!(
        text(&done).contains(&format!("downloaded {TAG}")),
        "{}",
        text(&done)
    );
}

/// The count for "no command needs Python" (#1236): a start on a clean home
/// runs with no Python, with the `machine.yaml` that the install wrote there
/// (#2488). The second start takes the refresh. A file that is not a mapping
/// gets a repair message before any write. The web app and the watcher are
/// left out: the test would leave them running.
#[test]
fn a_start_on_a_clean_home_runs_no_python() {
    if triple().is_none() {
        return;
    }
    let machine = machine();
    machine.install();
    let file = machine.checkout.join("private/machine.yaml");
    assert!(file.is_file());
    machine.careerbrew(&["start", "--no-web", "--no-watch", "--no-refresh"]);
    machine.careerbrew(&["start", "--no-web", "--no-watch"]);
    let original = std::fs::read(&file).unwrap();
    std::fs::write(&file, "- personal\n").unwrap();
    let data = machine.checkout.join("private");
    let before = common::data_tree(&data);
    let done = machine
        .command(machine.launcher())
        .env("CAREERBREW_EVENTS", "off")
        .args(["start", "--no-web", "--no-watch", "--no-refresh"])
        .output()
        .unwrap();
    assert_eq!(done.status.code(), Some(1), "{}", text(&done));
    assert!(done.stdout.is_empty(), "{}", text(&done));
    assert_eq!(String::from_utf8_lossy(&done.stderr),"error: machine.yaml, line 1: expected a mapping for role (fix: restore it from a backup). Nothing was changed.\n");
    assert_eq!(common::data_tree(&data), before);
    // Give refresh real work. The Git stand-in records the first source read.
    std::fs::write(
        data.join("work/tasks.yaml"),
        "tasks:\n- {id: t1, title: Synthetic task, status: open, source: user, estimate_h: 1}\n",
    )
    .unwrap();
    std::fs::write(
        data.join("work/sources.yaml"),
        "sources:\n- {kind: git, path: ~/sample-repo, authors: [sample@example.invalid]}\n",
    )
    .unwrap();
    script(
        &machine.fake.join("git"),
        r#"
if [ "$2" = "$HOME/sample-repo" ]; then
    echo "$3" >> "$HOME/refresh-calls"
    if [ "$3" = rev-parse ]; then echo 1111111111111111111111111111111111111111; fi
    exit 0
fi
exec /usr/bin/git "$@""#,
    );
    let calls = machine.home.join("refresh-calls");
    let args = ["start", "--no-web", "--no-watch"];
    let refreshed = machine
        .command(machine.launcher())
        .args(args)
        .output()
        .unwrap();
    assert_eq!(refreshed.status.code(), Some(1), "{}", text(&refreshed));
    assert!(refreshed.stdout.is_empty());
    assert_eq!(refreshed.stderr, done.stderr);
    assert!(!calls.exists(), "refresh ran before the machine repair");

    std::fs::write(file, original).unwrap();
    machine.careerbrew(&args);
    assert!(std::fs::read_to_string(calls)
        .unwrap()
        .lines()
        .any(|line| line == "log"));
    let calls = machine.home.join("python-calls");
    assert!(
        !calls.exists(),
        "{}",
        std::fs::read_to_string(&calls).unwrap_or_default()
    );
}

/// With no `.venv` the install cannot check its CPU. A later `uv run` may
/// make one for another CPU: the doctor names it and prints the fix (#2482).
#[test]
fn the_doctor_names_a_venv_that_a_later_uv_run_made_for_another_cpu() {
    if triple().is_none() {
        return;
    }
    for python_package in [true, false] {
        the_doctor_judges_a_wrong_cpu_venv(python_package);
    }
}

fn the_doctor_judges_a_wrong_cpu_venv(python_package: bool) {
    let machine = checkout_machine(python_package);
    script(&machine.fake.join("uv"), "exit 0");
    machine.install();
    let module = machine.checkout.join("src/careerbrew/__init__.py");
    if python_package {
        std::fs::create_dir_all(module.parent().unwrap()).unwrap();
        std::fs::write(&module, "").unwrap();
    }
    assert_eq!(module.exists(), python_package);
    let bin = machine.checkout.join(".venv/bin");
    std::fs::create_dir_all(&bin).unwrap();
    script(
        &bin.join("python"),
        "touch \"$HOME/interpreter-ran\"; exit 91",
    );
    script(
        &machine.fake.join("file"),
        "echo 'Mach-O 64-bit executable synthetic-cpu'",
    );
    script(
        &machine.fake.join("uv"),
        "touch \"$HOME/interpreter-ran\"; exit 91",
    );
    let done = machine
        .command("bash")
        .arg("scripts/doctor.sh")
        .output()
        .unwrap();
    let said = text(&done);
    assert!(!machine.home.join("interpreter-ran").exists());
    assert!(said.contains("venv is synthetic-cpu on "), "{said}");
    // The program answers, so the old environment blocks nothing (#3062).
    // It can go only when no Python package is left for the day watcher.
    assert_eq!(
        said.contains("the .venv folder can go"),
        !python_package,
        "{said}"
    );
    assert_eq!(
        said.contains("the day watcher can still need it -> fix: use scripts/native-program.sh"),
        python_package,
        "{said}"
    );
    assert!(!said.contains("FAIL  venv"), "{said}");
    std::fs::remove_file(machine.checkout.join("target/release/careerbrew-native")).unwrap();
    let missing = machine
        .command("bash")
        .arg("scripts/doctor.sh")
        .output()
        .unwrap();
    assert!(!missing.status.success());
    assert!(text(&missing).contains("native program missing"));
    assert!(!machine.home.join("interpreter-ran").exists());
}
