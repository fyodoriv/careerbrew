//! Keep exercising the pytest controller until the unit suite retires.
//! Each case owns its miniature checkout, configuration and startup marker.
use std::{
    fs,
    os::unix::fs::symlink,
    path::Path,
    process::{Command, Stdio},
    time::Duration,
};
use wait_timeout::ChildExt;

const PROBE: &str = "tests/unit/test_probe.py";
/// The probe starts the doctor twice, each time from a fresh shell.
const PROBE_TEST: &str = r#"import subprocess


def test_doctor_runs_twice(tmp_path):
    (tmp_path / "scripts").mkdir()
    (tmp_path / "scripts" / "doctor.sh").write_bytes(open("scripts/doctor.sh", "rb").read())
    for _ in range(2):
        out = subprocess.run(["bash", "scripts/doctor.sh"], cwd=tmp_path, capture_output=True, check=False)
        assert out.stdout
"#;
const OBSERVE: &str = r#"printf '%s %s %s %s\n' "${UV_PYTHON_DOWNLOADS-unset}" "${CHECK_EVALS-unset}" "${BASH_ENV-unset}" "${ENV-unset}" >> "$OBSERVED""#;

fn exercise(before: bool, edit: &str, expected: Option<&str>) {
    let scratch = tempfile::tempdir().unwrap();
    let root = scratch.path();
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    for path in ["tests/unit", "scripts", "bin", "home", ".venv"] {
        fs::create_dir_all(root.join(path)).unwrap();
    }
    let cfg = root.join(".venv/pyvenv.cfg");
    if before {
        fs::write(&cfg, "home = /opt/python/bin\n").unwrap();
    }
    // The probe starts Bash twice under the real autouse fixtures.
    // Instrument only the scratch doctor's entry, before it runs its checks.
    let conftest = "tests/unit/conftest.py";
    fs::copy(repo.join(conftest), root.join(conftest)).unwrap();
    fs::write(root.join(PROBE), PROBE_TEST).unwrap();
    let doctor = fs::read_to_string(repo.join("scripts/doctor.sh")).unwrap();
    fs::write(
        root.join("scripts/doctor.sh"),
        format!("{OBSERVE}\n{edit}\n{doctor}"),
    )
    .unwrap();
    for name in ["curl", "uv"] {
        symlink("/usr/bin/false", root.join("bin").join(name)).unwrap();
    }
    let marker = root.join("startup-ran");
    let startup = root.join("startup.sh");
    fs::write(&startup, "printf ran > \"$MARKER\"\n").unwrap();
    let caller = |program: &Path| {
        let mut cmd = Command::new(program);
        cmd.current_dir(root)
            .env_clear()
            .env("PATH", format!("{}/bin:/usr/bin:/bin", root.display()))
            .env("HOME", root.join("home"))
            .env("MARKER", &marker)
            .env("CHECK_EVALS", "1")
            .env("BASH_ENV", &startup)
            .env("ENV", &startup);
        cmd
    };
    assert!(caller(Path::new("/bin/bash"))
        .args(["-c", ":"])
        .status()
        .unwrap()
        .success());
    assert_eq!(fs::read(&marker).unwrap(), b"ran");
    fs::remove_file(&marker).unwrap();

    let observed = root.join("observed");
    let log = root.join("pytest.log");
    let mut child = caller(&repo.join(".venv/bin/python"))
        .env("OBSERVED", &observed)
        .env("CFG", &cfg)
        .args([
            "-I",
            "-B",
            "-m",
            "pytest",
            "-q",
            "-p",
            "no:cacheprovider",
            "--basetemp",
            "work",
            PROBE,
        ])
        .stdin(Stdio::null())
        .stdout(fs::File::create(&log).unwrap())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let Some(status) = child.wait_timeout(Duration::from_secs(300)).unwrap() else {
        let _ = child.kill();
        child.wait().unwrap();
        panic!("pytest controller timed out");
    };
    let output = fs::read_to_string(log).unwrap();
    assert!(!marker.exists(), "caller startup ran in a test child");
    assert_eq!(
        fs::read_to_string(observed).unwrap(),
        "never unset unset unset\n".repeat(2)
    );
    assert!(
        output.contains("1 passed"),
        "the doctor probe itself failed"
    );
    assert_eq!(status.code(), Some(i32::from(expected.is_some())));
    if let Some(message) = expected {
        assert!(
            output.contains(message),
            "missing controller failure: {message}"
        );
        assert!(output.contains("uv sync --locked --reinstall"));
    }
}

#[test]
fn absent_or_unchanged_configuration_and_clean_child_shells() {
    // Retired with Python (#304): it runs the pytest controller.
    if careerbrew_xtask::project::retired_here() {
        return;
    }
    exercise(false, "", None);
    exercise(true, "", None);
}

#[test]
fn controller_rejects_relinked_and_removed_configuration() {
    // Retired with Python (#304): it runs the pytest controller.
    if careerbrew_xtask::project::retired_here() {
        return;
    }
    exercise(
        true,
        r#"printf 'home = /tmp/temporary-test-home/bin\n' > "$CFG""#,
        Some("pyvenv.cfg changed during the unit run"),
    );
    exercise(
        true,
        r#"rm -f "$CFG""#,
        Some("pyvenv.cfg was removed during the unit run"),
    );
}
