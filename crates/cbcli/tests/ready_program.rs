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
    std::fs::create_dir_all(machine.launcher().parent().unwrap()).unwrap();
    script(&machine.launcher(),"# careerbrew launcher, written by scripts/install-launcher.sh\nmode=python\nchosen=yes\nexit 97");
    // The previous updater runs these repairs in order, without install.sh.
    let check = machine
        .command("bash")
        .args(["scripts/native-program.sh", "--check"])
        .output()
        .unwrap();
    assert!(!check.status.success(), "{check:?}");
    for repair in ["scripts/native-program.sh", "scripts/install-launcher.sh"] {
        ok(machine.command("bash").arg(repair));
    }
    machine.works_without_python();
}

#[test]
fn a_wrong_checksum_installs_nothing() {
    let Some(triple) = triple() else {
        return;
    };
    let machine = machine();
    let launcher = machine.launcher();
    std::fs::create_dir_all(launcher.parent().unwrap()).unwrap();
    // The December launcher resolves careerbrew in the project environment.
    // Model uv's command lookup without starting an interpreter.
    let console = machine.checkout.join(".venv/bin/careerbrew");
    std::fs::create_dir_all(console.parent().unwrap()).unwrap();
    script(&console, "echo working");
    script(
        &machine.fake.join("uv"),
        r#"[ "$1 $2" = "run --project" ] || exit 2
exec "$3/.venv/bin/$4" "$5""#,
    );
    script(
        &launcher,
        r#"# careerbrew launcher, written by scripts/install-launcher.sh
mode=python
exec uv run --project "$PWD" careerbrew "$@""#,
    );
    assert_eq!(
        ok(machine.command(&launcher).arg("--version")).trim(),
        "working"
    );
    // The upgrade story checks that the real sync removes this entry point.
    assert!(include_str!("../../../pyproject.toml").contains("package = false"));
    std::fs::remove_file(&console).unwrap();
    let old = machine
        .command(&launcher)
        .arg("--version")
        .output()
        .unwrap();
    assert_eq!(old.status.code(), Some(127), "{old:?}");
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
    // The old updater still runs the launcher repair after a failed download.
    for broken in [false, true] {
        if broken {
            let program = machine.checkout.join("target/release/careerbrew-native");
            std::fs::create_dir_all(program.parent().unwrap()).unwrap();
            script(&program, "exit 126");
        }
        let install = machine
            .command("bash")
            .arg("scripts/install-launcher.sh")
            .output()
            .unwrap();
        assert_eq!(install.status.code(), Some(1), "{install:?}");
        assert!(std::fs::read_to_string(&launcher)
            .unwrap()
            .lines()
            .any(|line| line == "mode=recovery"));
        let retry = machine
            .command(&launcher)
            .arg("--version")
            .output()
            .unwrap();
        assert!(!retry.status.success(), "{retry:?}");
        assert!(text(&retry).contains("checksum"), "{}", text(&retry));
        assert!(
            text(&retry).contains(&format!(
                "CAREERBREW_HOME='{}' '{}' --version",
                machine.checkout.join("private").display(),
                launcher.display()
            )),
            "{}",
            text(&retry)
        );
        assert!(!text(&retry).contains("working"));
    }
}

struct Rollback {
    _home: tempfile::TempDir,
    repo: PathBuf,
    bin: PathBuf,
    steps: String,
}

impl Rollback {
    fn new(folder: &str) -> Self {
        let home = tempfile::tempdir().unwrap();
        let root = home.path().canonicalize().unwrap().join(folder);
        let repo = root.join("current");
        let bin = root.join(".local/bin");
        for dir in [repo.join("scripts"), repo.join("private"), bin.clone()] {
            std::fs::create_dir_all(dir).unwrap();
        }
        script(
            &bin.join("uv"),
            r#"test -z "${CAREERBREW_WEB_BIN:-}${CAREERBREW_NATIVE_BIN:-}" || exit 2
[ "$*" = "sync --locked" ]"#,
        );
        script(
            &repo.join("scripts/build-web.sh"),
            r#"if [ -x "$HOME/.local/bin/npm" ]; then npm ci || exit 1; fi
mkdir -p web/dist && echo ready > web/dist/index.html"#,
        );
        script(
            &repo.join("scripts/rust-readiness.sh"),
            r#"rust_readiness() { [ -x "$HOME/.local/bin/cargo" ]; }"#,
        );
        script(&repo.join("scripts/build-native.sh"), "exit 1");
        script(
            &repo.join("scripts/native-program.sh"),
            r#"if [ -x "$HOME/.local/bin/cargo" ]; then cargo build || exit 1; fi
mkdir -p target/release && ln -sf "${FIXTURE_PROGRAM:-$PWD/scripts/native-output}" target/release/careerbrew-native
if [ -n "${FIXTURE_RELEASE:-}" ]; then echo "$FIXTURE_RELEASE" > target/release/careerbrew-native.release; fi
if [ -n "${FIXTURE_PREPARE:-}" ]; then
  [ "$CAREERBREW_MACHINE_ROLE" = personal ] || exit 1
  printf 'prepared\n' > "${CAREERBREW_BIN_DIR:-$HOME/.local/bin}/careerbrew"
  echo "$CAREERBREW_BIN_DIR" > "$HOME/prepared-in"
fi"#,
        );
        script(
            &repo.join("scripts/native-output"),
            r#"test -z "${CAREERBREW_WEB_BIN:-}${CAREERBREW_NATIVE_BIN:-}" || exit 2
printf '%s\n' "$CAREERBREW_HOME" "$CAREERBREW_NATIVE_REPO" "$1""#,
        );
        let git = |args: &[&str]| {
            ok(Command::new("git")
                .env_clear()
                .env("HOME", &root)
                .env("PATH", SYSTEM)
                .current_dir(&repo)
                .args(args))
        };
        git(&["init", "-b", "main"]);
        git(&[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=test@example.com",
            "commit",
            "--allow-empty",
            "-m",
            "older release",
        ]);
        git(&["add", "scripts"]);
        git(&[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=test@example.com",
            "commit",
            "-m",
            "release",
        ]);
        let pin = git(&["rev-parse", "HEAD"]);
        git(&["tag", "v2.0.0"]);
        git(&[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=test@example.com",
            "commit",
            "--allow-empty",
            "-m",
            "update",
        ]);
        let release = include_str!("../../../config/rollback-commit.txt").trim();
        assert!(release.len() == 40 && release.bytes().all(|b| b.is_ascii_hexdigit()));
        std::fs::create_dir_all(repo.join("config")).unwrap();
        std::fs::write(repo.join("config/rollback-commit.txt"), pin).unwrap();
        let steps = rollback_steps().to_owned();
        Self {
            _home: home,
            repo,
            bin,
            steps,
        }
    }

    fn command(&self, name: &str) -> Command {
        let mut cmd = Command::new(name);
        cmd.current_dir(&self.repo)
            .env_clear()
            .env("HOME", self.repo.parent().unwrap())
            .env("PATH", format!("{}:{SYSTEM}", self.bin.display()));
        cmd
    }

    fn install(&self) -> Command {
        let mut cmd = self.command("bash");
        cmd.args(["-c", &self.steps]);
        cmd
    }
}

#[test]
fn rollback_protects_saved_checks_verifies_backups_and_accepts_old_proof_ids() {
    // Only the December upgrade job supplies a real release and checkout.
    let remote = std::env::var_os("CAREERBREW_DECEMBER_REMOTE");
    let fixture = if let Some(remote) = &remote {
        let home = tempfile::tempdir().unwrap();
        let root = home.path().canonicalize().unwrap();
        let repo = root.join("current");
        let bin = root.join(".local/bin");
        std::fs::create_dir_all(&bin).unwrap();
        ok(Command::new("git")
            .args(["clone", "--shared"])
            .arg(remote)
            .arg(&repo));
        Rollback {
            _home: home,
            repo,
            bin,
            steps: rollback_steps().to_owned(),
        }
    } else {
        Rollback::new("client")
    };
    let data = careerbrew_vault::test_home::marked(fixture.repo.join("private"));
    let key = fixture.repo.join("archive.key");
    let backups = fixture.repo.join("archives");
    std::fs::create_dir_all(&data).unwrap();
    let native = if remote.is_some() {
        concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../target/release/careerbrew-native"
        )
    } else {
        env!("CARGO_BIN_EXE_careerbrew-native")
    };
    let cli = |program: &str| {
        let mut cmd = fixture.command(program);
        cmd.env("CAREERBREW_KEY_FILE", &key)
            .env("CAREERBREW_BACKUP_DIRS", &backups)
            .env("DO_NOT_TRACK", "1")
            .env("CAREERBREW_NOW", "2026-12-10T10:00:00+00:00");
        cmd
    };
    std::fs::write(data.join(".plaintext"), "").unwrap();
    std::fs::write(
        data.join("settings.yaml"),
        "timezone: Etc/UTC\nwork_checkouts: []\n",
    )
    .unwrap();
    let current = || {
        let mut cmd = cli(native);
        cmd.env("CAREERBREW_HOME", &data);
        cmd
    };
    let ran = fixture.repo.join("check-ran");
    ok(current().args([
        "day",
        "question",
        "add",
        "/careerbrew",
        "Synthetic ask",
        "--recheck",
        &format!("touch {}", ran.display()),
    ]));
    // Adding the question runs its check once. Only a second run would break rollback.
    assert!(ran.is_file());
    std::fs::remove_file(&ran).unwrap();
    // Only the record syncs. The local approval does not travel with it.
    std::fs::remove_dir_all(
        fixture
            .repo
            .parent()
            .unwrap()
            .join(".local/state/careerbrew/rechecks"),
    )
    .unwrap();
    let archives = careerbrew_vault::synthetic_transfer::write_legacy_fixture(
        &data,
        &key,
        std::slice::from_ref(&backups),
        "20261210T000000Z",
    )
    .unwrap();

    let url = "https://example.com/rollback";
    let old = format!(
        "p{}",
        &careerbrew_sessions::digest(&format!("url:{url}"))[..10]
    );
    let proof = serde_json::json!({
        "id":old, "key":format!("url:{url}"), "claim":"Improved parser", "project":"parser",
        "start":"2026-11-03", "end":"2026-11-03", "role":"led", "status":"merged",
        "metric":"", "metric_scope":"", "co_owners":[], "history":[],
        "sources":[{"url":url, "fetched_at":"2026-12-10T09:00:00+00:00"}],
        "verdict":"pass", "round":1, "judged_at":"2026-12-10T10:00:00+00:00"
    });
    std::fs::create_dir_all(data.join("work/proofs")).unwrap();
    std::fs::write(data.join("work/proofs/records.jsonl"), format!("{proof}\n")).unwrap();
    let terminal = |mut cmd: Command| {
        let (mut reader, writer) = common::terminal_pair();
        let mut child = cmd.stdout(writer).spawn().unwrap();
        drop(cmd);
        let out = common::read_terminal(&mut reader);
        assert!(child.wait().unwrap().success(), "{out}");
        out
    };
    let mut list = current();
    list.args(["work", "proofs", "list"]);
    let listed = terminal(list);
    assert!(listed.contains(&format!("old id {old}")), "{listed}");

    if remote.is_some() {
        ok(fixture
            .install()
            .env("PATH", std::env::var_os("PATH").unwrap())
            .env("RUSTC", "/nonexistent")
            .env("CAREERBREW_TEST_RELEASE", "1")
            .env(
                "CAREERBREW_RELEASE_URL",
                std::env::var_os("CAREERBREW_RELEASE_URL").unwrap(),
            ));
        let restored = fixture.repo.parent().unwrap().join("careerbrew-rollback");
        assert_eq!(
            ok(Command::new("git")
                .current_dir(&restored)
                .args(["rev-parse", "HEAD"]))
            .trim(),
            include_str!("../../../config/rollback-commit.txt").trim()
        );
        assert_eq!(
            std::fs::read_to_string(restored.join("target/release/careerbrew-native.release"))
                .unwrap()
                .trim(),
            "v9998.0.0"
        );
    } else {
        ok(fixture.install().env("FIXTURE_PROGRAM", native));
    }
    let restored = || cli("careerbrew");
    let waiting = ok(restored().args(["day", "question", "recheck"]));
    assert!(
        waiting.contains("1 saved check(s) wait for your yes on this machine"),
        "{waiting}"
    );
    assert!(!ran.exists());
    let verified = ok(restored().args(["backup", "verify"]));
    assert!(
        verified.contains(archives[0].file_name().unwrap().to_str().unwrap()),
        "{verified}"
    );
    let mut retire = restored();
    retire.args(["work", "proofs", "retire", &old, "--reason", "superseded"]);
    let retired = terminal(retire);
    assert!(retired.contains(": retired"), "{retired}");
}

#[test]
fn rollback_clears_the_native_override_during_setup_and_on_every_call() {
    let fixture = Rollback::new("test home");
    ok(fixture.install().env("CAREERBREW_NATIVE_BIN", "new-cli"));
    let shown = ok(fixture
        .command("careerbrew")
        .env("CAREERBREW_NATIVE_BIN", "new-cli")
        .arg("--version"));
    assert_eq!(shown.lines().last(), Some("--version"));
}

#[test]
fn rollback_expands_the_home_before_saving_the_absolute_records_path() {
    let fixture = Rollback::new("test home");
    let home = fixture.repo.parent().unwrap();
    std::fs::create_dir(home.join("records")).unwrap();
    for (given, expected) in [("~/records", home.join("records")), ("~", home.to_owned())] {
        ok(fixture.install().env("CAREERBREW_HOME", given));
        let shown = ok(fixture.command("careerbrew").arg("open"));
        assert_eq!(shown.lines().next(), expected.to_str());
    }
}

#[test]
fn corporate_rollback_requires_approval_before_sync_even_with_rust() {
    let fixture = Rollback::new("work machine");
    std::fs::write(fixture.repo.join("private/machine.yaml"), "CBV1\nsealed\n").unwrap();
    let release = fixture.repo.join("target/release");
    std::fs::create_dir_all(&release).unwrap();
    script(
        &release.join("careerbrew-native"),
        "echo 'role: corporate label: work'",
    );
    script(&fixture.bin.join("uv"), r#"touch "$HOME/sync-started""#);
    let sync = fixture.repo.parent().unwrap().join("sync-started");
    for compiler in [false, true] {
        if compiler {
            script(&fixture.bin.join("cargo"), "exit 0");
        }
        let blocked = fixture
            .install()
            .env("CAREERBREW_MACHINE_ROLE", "personal")
            .output()
            .unwrap();
        assert!(!sync.exists(), "uv ran before approval");
        assert!(!blocked.status.success());
        assert!(text(&blocked).contains("git config careerbrew.allowDownload true"));
    }
    ok(fixture
        .command("git")
        .args(["config", "careerbrew.allowDownload", "true"]));
    ok(&mut fixture.install());
    assert!(sync.exists());
}

#[test]
fn rollback_without_the_current_program_builds_or_requires_download_approval() {
    for compiler in [true, false] {
        let fixture = Rollback::new("test home");
        std::fs::write(fixture.repo.join("private/machine.yaml"), "CBV1\nsealed\n").unwrap();
        if compiler {
            script(&fixture.bin.join("cargo"), "exit 0");
            script(
                &fixture.bin.join("uv"),
                r#"[ "$UV_OFFLINE:$CARGO_NET_OFFLINE:$npm_config_offline" = 1:true:true ]"#,
            );
        } else {
            let blocked = fixture
                .install()
                .env("CAREERBREW_MACHINE_ROLE", "personal")
                .output()
                .unwrap();
            assert!(!blocked.status.success());
            assert!(
                text(&blocked).contains("git config careerbrew.allowDownload true"),
                "{}",
                text(&blocked)
            );
            assert!(!fixture.bin.join("careerbrew").exists());
            ok(fixture
                .command("git")
                .args(["config", "careerbrew.allowDownload", "true"]));
        }
        ok(&mut fixture.install());
        assert!(ok(fixture.command("careerbrew").arg("where")).contains("careerbrew-rollback"));
    }
}

#[test]
fn unreadable_machine_prompts_before_building_and_explains_each_offline_miss() {
    for (missing, expected) in [
        ("uv", "uv\n"),
        ("cargo", "uv\ncargo\n"),
        ("npm", "uv\ncargo\nnpm\n"),
        ("", "uv\ncargo\nnpm\n"),
    ] {
        let fixture = Rollback::new("client");
        std::fs::write(fixture.repo.join("private/machine.yaml"), "CBV1\nsealed\n").unwrap();
        for tool in ["uv", "cargo", "npm"] {
            script(
                &fixture.bin.join(tool),
                r#"tool=${0##*/}
[ "$UV_OFFLINE:$CARGO_NET_OFFLINE:$npm_config_offline" = "$EXPECTED_MODE" ] || exit 2
echo "$tool" >> "$HOME/tools"
[ "$tool" != "$MISSING" ]"#,
            );
        }
        let personal = missing.is_empty();
        let answer = if personal { "personal" } else { "work" };
        let done = fixture
            .command("bash")
            .args(["-c", &format!("{} <<< {answer}", fixture.steps.trim())])
            .env("MISSING", missing)
            .env("EXPECTED_MODE", if personal { "::" } else { "1:true:true" })
            .output()
            .unwrap();
        let log = text(&done);
        assert_eq!(
            std::fs::read_to_string(fixture.repo.parent().unwrap().join("tools"))
                .unwrap_or_default(),
            expected,
            "{log}"
        );
        assert_eq!(done.status.success(), personal, "{log}");
        assert_eq!(fixture.bin.join("careerbrew").exists(), personal);
        if !personal {
            assert!(
                log.contains("git config careerbrew.allowDownload true"),
                "{log}"
            );
            assert!(
                !log.contains("Reconnect") && !log.contains("network"),
                "{log}"
            );
        }
    }
}

#[test]
fn sealed_personal_rollback_stages_away_from_the_installed_launcher() {
    let fixture = Rollback::new("test home");
    std::fs::write(fixture.repo.join("private/machine.yaml"), "CBV1\nsealed\n").unwrap();
    let launcher = fixture.bin.join("careerbrew");
    script(
        &launcher,
        "# careerbrew launcher, written by scripts/install-launcher.sh\necho original",
    );
    let original = std::fs::read(&launcher).unwrap();
    ok(fixture.command("git").args(["tag", "v1.0.0", "main~2"]));
    let old = fixture
        .command("bash")
        .args(["-c", &format!("{} <<< personal", fixture.steps.trim())])
        .env("FIXTURE_PREPARE", "1")
        .env("FIXTURE_RELEASE", "v1.0.0")
        .output()
        .unwrap();
    assert!(!old.status.success());
    assert!(
        text(&old).contains("does not contain the rollback pin"),
        "{}",
        text(&old)
    );
    let stage =
        std::fs::read_to_string(fixture.repo.parent().unwrap().join("prepared-in")).unwrap();
    assert_ne!(Path::new(stage.trim()), fixture.bin);
    assert!(!Path::new(stage.trim()).exists());
    assert_eq!(std::fs::read(launcher).unwrap(), original);
}

#[test]
fn rollback_needs_a_release_tag_on_the_pin_only_for_downloads() {
    let fixture = Rollback::new("client");
    ok(fixture.command("git").args(["tag", "-d", "v2.0.0"]));
    ok(fixture.command("git").args(["tag", "v1.0.0", "main~2"]));
    ok(fixture.command("git").args(["tag", "v3.0.0", "main"]));
    script(&fixture.bin.join("uv"), r#"touch "$HOME/sync-started""#);
    let stopped = fixture.install().output().unwrap();
    assert!(!stopped.status.success());
    assert!(
        text(&stopped).contains("No release tag points to the rollback pin"),
        "{}",
        text(&stopped)
    );
    assert!(!fixture.repo.parent().unwrap().join("sync-started").exists());
    assert!(!fixture.bin.join("careerbrew").exists());
    script(&fixture.bin.join("cargo"), "exit 0");
    ok(&mut fixture.install());
    assert!(fixture.bin.join("careerbrew").is_file());
}

#[test]
fn rollback_refuses_a_working_download_older_than_the_pin() {
    let fixture = Rollback::new("test home");
    script(
        &fixture.bin.join("careerbrew"),
        "# careerbrew launcher, written by scripts/install-launcher.sh\necho original",
    );
    ok(fixture.command("git").args(["tag", "v1.0.0", "main~2"]));
    let old = fixture
        .install()
        .env("FIXTURE_RELEASE", "v1.0.0")
        .output()
        .unwrap();
    assert!(!old.status.success());
    assert!(
        text(&old).contains("does not contain the rollback pin"),
        "{}",
        text(&old)
    );
    assert!(text(&old).contains("Rust toolchain"));
    assert_eq!(ok(&mut fixture.command("careerbrew")), "original\n");
    ok(fixture.install().env("FIXTURE_RELEASE", "v2.0.0"));
    assert!(ok(fixture.command("careerbrew").arg("where")).contains("careerbrew-rollback"));
}

#[test]
fn rollback_refuses_an_explicitly_empty_home_before_switching() {
    let fixture = Rollback::new("test home");
    script(
        &fixture.bin.join("careerbrew"),
        "# careerbrew launcher, written by scripts/install-launcher.sh\necho original",
    );
    let result = fixture
        .install()
        .env("CAREERBREW_HOME", "")
        .output()
        .unwrap();
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("CAREERBREW_HOME is empty"));
    assert_eq!(ok(&mut fixture.command("careerbrew")), "original\n");
    assert!(!fixture
        .repo
        .parent()
        .unwrap()
        .join("careerbrew-rollback")
        .exists());
}

#[test]
fn rollback_passes_the_old_refresh_checks_without_following_main() {
    let fixture = Rollback::new("test home");
    ok(&mut fixture.install());
    let git = |args: &[&str]| {
        ok(fixture
            .command("git")
            .args(["-C", "../careerbrew-rollback"])
            .args(args))
    };
    git(&["symbolic-ref", "--quiet", "--short", "HEAD"]);
    git(&["rev-parse", "--abbrev-ref", "--symbolic-full-name", "@{u}"]);
    assert!(git(&["status", "--porcelain", "--untracked-files=no"]).is_empty());
    git(&["fetch", "--quiet", "--no-tags"]);
    assert_eq!(
        git(&["rev-list", "--left-right", "--count", "HEAD...@{u}"]).trim(),
        "0\t0"
    );
    assert_eq!(git(&["rev-parse", "HEAD"]), git(&["rev-parse", "main^"]));
}

#[test]
fn rollback_leaves_an_unrelated_previous_folder_and_launcher_alone() {
    let fixture = Rollback::new("test home");
    script(
        &fixture.bin.join("careerbrew"),
        "# careerbrew launcher, written by scripts/install-launcher.sh\necho original",
    );
    let previous = fixture.repo.parent().unwrap().join("careerbrew-rollback");
    std::fs::create_dir(&previous).unwrap();
    let note = previous.join("keep");
    std::fs::write(&note, "previous").unwrap();
    let done = fixture.install().output().unwrap();
    assert!(!done.status.success());
    assert!(text(&done).contains("fresh clone"), "{}", text(&done));
    assert_eq!(std::fs::read_to_string(note).unwrap(), "previous");
    assert_eq!(ok(&mut fixture.command("careerbrew")), "original\n");
}

#[test]
fn rollback_can_retry_after_staging_fails_without_redirecting_records() {
    let fixture = Rollback::new("test home");
    let launcher = fixture.bin.join("careerbrew");
    script(
        &launcher,
        "# careerbrew launcher, written by scripts/install-launcher.sh\necho original",
    );
    let fail = fixture.bin.join("mktemp");
    script(&fail, "exit 1");
    let done = fixture.install().output().unwrap();
    assert!(!done.status.success());
    assert!(text(&done).contains("free disk space"), "{}", text(&done));
    assert_eq!(ok(&mut fixture.command("careerbrew")), "original\n");
    std::fs::remove_file(fail).unwrap();
    ok(&mut fixture.install());
    let shown = ok(fixture.command("careerbrew").arg("open"));
    assert_eq!(
        shown.lines().next().unwrap(),
        fixture.repo.join("private").to_str().unwrap()
    );
}

#[test]
fn rollback_open_drops_the_incompatible_web_component() {
    let fixture = Rollback::new("test home");
    ok(&mut fixture.install());
    let shown = ok(fixture
        .command("careerbrew")
        .env("CAREERBREW_WEB_BIN", "new-web-component")
        .env("CAREERBREW_NATIVE_BIN", "new-cli")
        .arg("open"));
    assert_eq!(shown.lines().last(), Some("open"));
    let root = ok(fixture.command("careerbrew").arg("where"));
    ok(
        Command::new(Path::new(root.trim()).join("target/release/careerbrew-native"))
            .arg("--version"),
    );
}

#[test]
fn rollback_keeps_quotes_in_checkout_and_records_paths() {
    let fixture = Rollback::new("O'Brien apps");
    ok(&mut fixture.install());
    let root = fixture.repo.parent().unwrap().join("careerbrew-rollback");
    let shown = ok(fixture.command("careerbrew").arg("open"));
    assert_eq!(
        shown,
        format!(
            "{}\n{}\nopen\n",
            fixture.repo.join("private").display(),
            root.display()
        )
    );
    assert_eq!(
        ok(fixture.command("careerbrew").arg("where")).trim(),
        root.to_str().unwrap()
    );
}

#[test]
fn scheduled_job_check_only_shows_launch_fields_for_matching_jobs() {
    let fixture = Rollback::new("client");
    let scan = include_str!("../../../INSTALL.md")
        .split_once("## Check scheduled jobs before updating")
        .unwrap()
        .1
        .split("```bash")
        .nth(1)
        .unwrap()
        .split("```")
        .next()
        .unwrap();
    let home = fixture.repo.parent().unwrap();
    let jobs = home.join("Library/LaunchAgents");
    std::fs::create_dir_all(&jobs).unwrap();
    for job in [
        "args.plist",
        "broken.plist",
        "empty.plist",
        "one.plist",
        "other-args.plist",
        "other-program.plist",
        "program.plist",
    ] {
        std::fs::write(jobs.join(job), "").unwrap();
    }
    script(
        &fixture.bin.join("plutil"),
        r#"if [ "$1" = -lint ]; then
  case "$2" in */broken.plist) exit 1 ;; *) exit 0 ;; esac
fi
case "$2:$6" in
Label:*/one.plist) echo first ;;
Label:*) echo example ;;
Program:*/one.plist) echo /bin/python3 ;;
ProgramArguments:*/one.plist) echo '["uv","--token","PLANTED-VALUE"]' ;;
Program:*/program.plist) echo /bin/careerbrew ;;
ProgramArguments:*/args.plist) echo '["/bin/uv","run"]' ;;
Program:*/other-program.plist) echo /bin/other ;;
ProgramArguments:*/other-args.plist) echo '["other"]' ;;
*) echo "missing key" ; exit 1 ;;
esac"#,
    );
    let out = ok(fixture.command("bash").args(["-c", scan]));
    assert!(!out.contains("PLANTED-VALUE"));
    assert_eq!(
        out.trim(),
        "args.plist example uv\nbroken.plist unreadable\nempty.plist unreadable\none.plist first python uv\nprogram.plist example careerbrew"
    );
}

#[test]
fn scheduled_job_uses_the_loaded_label_even_when_the_file_name_differs() {
    let fixture = Rollback::new("client");
    let reload = include_str!("../../../INSTALL.md")
        .split_once("## Check scheduled jobs before updating")
        .unwrap()
        .1
        .split("## ")
        .next()
        .unwrap()
        .split("```bash")
        .nth(2)
        .unwrap()
        .split("```")
        .next()
        .unwrap();
    script(
        &fixture.bin.join("plutil"),
        r#"[ "$*" = "-extract Label raw -o - $HOME/Library/LaunchAgents/FILE.plist" ] || exit 1
echo example.loaded"#,
    );
    script(&fixture.bin.join("id"), "echo 501");
    let bin = &fixture.bin;
    script(&bin.join("launchctl"), r#"echo "$*" >>"$HOME/calls""#);
    ok(fixture.command("bash").args(["-c", reload]));
    let out = std::fs::read_to_string(fixture.repo.parent().unwrap().join("calls")).unwrap();
    assert_eq!(
        out.lines().collect::<Vec<_>>(),
        [
            "print gui/501/example.loaded",
            "bootout gui/501/example.loaded",
            &format!(
                "bootstrap gui/501 {}/Library/LaunchAgents/FILE.plist",
                fixture.repo.parent().unwrap().display()
            ),
            "print gui/501/example.loaded",
        ]
    );
}

fn rollback_steps() -> &'static str {
    include_str!("../../../INSTALL.md")
        .split_once("### Roll back to the previous release")
        .unwrap()
        .1
        .split("```bash")
        .nth(1)
        .unwrap()
        .split("```")
        .next()
        .unwrap()
}

#[test]
fn rollback_builds_the_old_homepage_before_switching_launchers() {
    let mut lines = rollback_steps().lines().map(str::trim);
    for required in [
        "set -eu",
        "cd ../careerbrew-rollback",
        "uv sync --locked",
        r#"CAREERBREW_MACHINE_ROLE="$role" scripts/native-program.sh"#,
        "target/release/careerbrew-native --version",
        "scripts/build-web.sh",
        "test -s web/dist/index.html",
        r#"mv "$tmp" "$launcher""#,
    ] {
        assert!(
            lines.any(|line| line == required),
            "missing or out of order: {required}"
        );
    }
}

#[test]
fn december_repair_rejects_a_failed_version_with_matching_output() {
    let upgrade = include_str!("../../../scripts/december-upgrade.sh");
    let helper = upgrade.split_once("check_version() {").unwrap().1;
    let helper = helper.split_once("\n}").unwrap().0;
    let check = upgrade
        .split_once(r#"grep -qx 'mode=native' "$launcher""#)
        .unwrap()
        .1
        .split_once("    exit 0")
        .unwrap()
        .0;
    let check = format!("exec 3>&2\ncheck_version() {{{helper}\n}}\n{check}");
    let dir = tempfile::tempdir().unwrap();
    let launcher = dir.path().join("careerbrew");
    script(&launcher, "echo fixture-version\nexit 7");
    script(&dir.path().join("timeout"), r#"shift; exec "$@""#);
    let out = Command::new("/bin/bash")
        .args(["-eu", "-c", &check])
        .env_clear()
        .env("PATH", dir.path())
        .env("launcher", launcher)
        .env("expected", "fixture-version")
        .env("scenario", "control")
        .output()
        .unwrap();
    assert!(!out.status.success(), "{out:?}");
    assert!(
        text(&out).contains("repaired launcher version check failed: expected exit 0 'fixture-version', got 7 'fixture-version'"),
        "{out:?}"
    );
    assert!(out.stdout.is_empty());
}

#[test]
fn a_legacy_rollback_request_cannot_replace_the_native_launcher() {
    if triple().is_none() {
        return;
    }
    let machine = machine();
    machine.install();
    assert!(std::fs::read_to_string(machine.launcher())
        .unwrap()
        .contains("\nmode=native\n"));
    let before = std::fs::read(machine.launcher()).unwrap();
    let rejected = machine
        .command("bash")
        .args(["scripts/install-launcher.sh", "--python"])
        .output()
        .unwrap();
    assert_eq!(rejected.status.code(), Some(64));
    assert!(
        text(&rejected).contains("Run scripts/install-launcher.sh --native. Nothing was changed.")
    );
    assert_eq!(std::fs::read(machine.launcher()).unwrap(), before);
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
    assert_eq!(status.code(), Some(1), "{shown}");
    assert!(!machine.checkout.join("private/machine.yaml").exists());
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
    // Offline, with and without the installed tag in the local tag list.
    std::fs::remove_dir_all(&machine.releases).unwrap();
    for remove_tag in [false, true] {
        if remove_tag {
            ok(machine.command("git").args(["tag", "-d", TAG]));
        }
        let done = get();
        assert_eq!(done.status.code(), Some(1), "{}", text(&done));
        let notice = String::from_utf8(done.stderr).unwrap();
        assert!(notice.contains("v9.9.10"), "{notice}");
        assert!(notice.contains(TAG) && notice.contains("stays"), "{notice}");
        kept();
    }
    // Recovery must switch launchers instead of trapping the user in retries.
    script(
        &machine.launcher(),
        "# careerbrew launcher, written by scripts/install-launcher.sh\nexit 97",
    );
    ok(machine.command("bash").arg("scripts/install-launcher.sh"));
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

/// A new release that cannot refresh plugins must report the failed repair.
#[test]
fn a_plugin_refresh_refusal_never_retries_through_uv() {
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
    let done = machine
        .command(machine.checkout.join("target/release/careerbrew-native"))
        .args(["update", "--json"])
        .env("CAREERBREW_NATIVE_REPO", &machine.checkout)
        .output()
        .unwrap();
    assert!(!done.status.success(), "{}", text(&done));
    assert!(text(&done).contains("exit code 64"), "{}", text(&done));
    assert!(!log.exists());
}

#[test]
fn an_interrupted_upgrade_keeps_the_old_program_offline_and_retries_online() {
    if triple().is_none() {
        return;
    }
    let machine = machine();
    machine.install();
    release_at(&machine, "v9.9.10", "2099-01-01T00:00:00Z");
    let marker = machine
        .checkout
        .join("target/release/careerbrew-native.release");
    let mv = machine.fake.join("mv");
    script(
        &mv,
        r#"if [ "${3:-}" = target/release/careerbrew-native ]; then exit 130; fi
exec /bin/mv "$@""#,
    );
    let get = || {
        machine
            .command("bash")
            .arg("scripts/native-program.sh")
            .output()
            .unwrap()
    };
    let stopped = get();
    assert_eq!(stopped.status.code(), Some(130), "{}", text(&stopped));
    std::fs::remove_file(mv).unwrap();
    assert_eq!(std::fs::read_to_string(&marker).unwrap(), "unfinished\n");

    let offline = machine.releases.with_file_name("offline");
    std::fs::rename(&machine.releases, &offline).unwrap();
    let done = get();
    assert_eq!(done.status.code(), Some(1), "{}", text(&done));
    let notice = String::from_utf8(done.stderr).unwrap();
    assert_eq!(notice.lines().count(), 1, "{notice}");
    assert!(notice.contains("Keeping the working program"), "{notice}");
    machine.works_without_python();
    assert_eq!(std::fs::read_to_string(&marker).unwrap(), "unfinished\n");

    std::fs::rename(offline, &machine.releases).unwrap();
    let retry = get();
    assert!(retry.status.success(), "{}", text(&retry));
    assert_eq!(std::fs::read_to_string(marker).unwrap(), "v9.9.10\n");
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

#[test]
fn a_stale_environment_does_not_block_the_installed_program() {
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
    let refreshed = ok(machine.command("bash").arg("scripts/install-launcher.sh"));
    assert!(refreshed.contains("careerbrew --version."), "{refreshed}");
    machine.works_without_python();
    std::fs::rename(
        machine.checkout.join(".venv"),
        machine.checkout.join("saved-env"),
    )
    .unwrap();
    script(&machine.launcher(),"# careerbrew launcher, written by scripts/install-launcher.sh\nmode=python\nchosen=yes\nexit 97");
    let out = ok(machine.command("bash").arg("scripts/install-launcher.sh"));
    assert_eq!(
        out.lines()
            .filter(|line| line.contains("Installed the native launcher."))
            .count(),
        1
    );
    assert!(out.contains("careerbrew --version."), "{out}");
    machine.works_without_python();
    assert!(machine.checkout.join("saved-env/bin/python").exists());
    assert!(said.contains("venv is synthetic-cpu on "), "{said}");
    // The program answers, so the old environment blocks nothing (#3062).
    assert!(said.contains("the .venv folder can go"), "{said}");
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
