use serde_json::json;
use std::{
    fs,
    os::unix::fs::{symlink, PermissionsExt},
    path::Path,
    process::Command,
};

fn tool(p: &Path, body: &str) {
    fs::write(
        p,
        format!("#!/bin/sh\n[ \"$RUSTUP_AUTO_INSTALL\" = 0 ] || exit 9\n{body}\n"),
    )
    .unwrap();
    fs::set_permissions(p, fs::Permissions::from_mode(0o755)).unwrap();
}

fn fixture() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let scripts = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .join("scripts");
    fs::create_dir(root.join("scripts")).unwrap();
    fs::create_dir(root.join("bin")).unwrap();
    fs::create_dir_all(root.join("crates/exercises")).unwrap();
    for file in ["Cargo.toml", "crates/exercises/Cargo.toml"] {
        fs::write(root.join(file), "").unwrap();
    }
    fs::copy(
        scripts.join("rust-readiness.sh"),
        root.join("scripts/rust-readiness.sh"),
    )
    .unwrap();
    // Only the offline section. Do not run any machine or network probes.
    let source = fs::read_to_string(scripts.join("doctor.sh")).unwrap();
    let section = source
        .split_once("rust_ready=0")
        .unwrap()
        .1
        .split_once("if [ -f .env.example ]")
        .unwrap()
        .0;
    fs::write(root.join("probe.sh"),format!("ok() {{ echo \"ok    $1\"; }}\nfail() {{ echo \"FAIL  $1 -> fix: $2\"; fails=1; }}\nfails=0\nrust_ready=0{section}\nexit \"$fails\"\n")).unwrap();
    fs::write(root.join("rust-toolchain.toml"),"[toolchain]\nchannel = \"1.2.3\"\nprofile = \"minimal\"\ncomponents = [\"clippy\", \"rustfmt\"]\n").unwrap();
    tool(&root.join("bin/rustc"), "echo 'release: 1.2.3'");
    tool(
        &root.join("bin/cargo"),
        r#"case "$*" in
    --version) echo 'cargo 1.2.3 (fixture)' ;;
    'run --quiet --locked --offline -p careerbrew-xtask --bin offline-doctor') exec "$OFFLINE_DOCTOR" ;;
    'metadata --locked --offline --no-deps --format-version 1') cat metadata ;;
    *) exit 9 ;;
esac"#,
    );
    tool(&root.join("bin/rustfmt"), "echo 'rustfmt 1'");
    tool(&root.join("bin/clippy-driver"), "echo 'clippy 1'");
    dir
}

#[test]
fn a_crashed_probe_does_not_print_raw_compiler_output() {
    let dir = fixture();
    let root = dir.path();
    tool(&root.join("bin/crash"), "echo PRIVATE_CANARY >&2; exit 101");
    let out = Command::new("/bin/bash")
        .arg("probe.sh")
        .current_dir(root)
        .env_clear()
        .env("HOME", root)
        .env("OFFLINE_DOCTOR", root.join("bin/crash"))
        .env("PATH", format!("{}/bin:/usr/bin:/bin", root.display()))
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stdout).contains("exit 101"));
    for stream in [out.stdout, out.stderr] {
        assert!(!String::from_utf8_lossy(&stream).contains("PRIVATE_CANARY"));
    }
}

fn compare(root: &Path, full: bool, override_name: &str, expected: bool) {
    let run = |native| {
        let mut cmd = if native {
            let mut cmd = Command::new(env!("CARGO_BIN_EXE_offline-doctor"));
            if !full {
                cmd.arg("--toolchain-only");
            }
            cmd
        } else {
            let mut cmd = Command::new("/bin/bash");
            cmd.arg(if full {
                "probe.sh"
            } else {
                "scripts/rust-readiness.sh"
            });
            cmd
        };
        cmd.env_clear()
            .env("HOME", root)
            .env("OFFLINE_DOCTOR", env!("CARGO_BIN_EXE_offline-doctor"))
            .env(
                "PATH",
                format!("{0}/proxy:{0}/bin:/usr/bin:/bin", root.display()),
            )
            .current_dir(root);
        if !override_name.is_empty() {
            cmd.env(override_name, "other");
        }
        let out = cmd.output().unwrap();
        assert_eq!(out.status.success(), expected, "native={native} {out:?}");
        out
    };
    assert_eq!(run(true), run(false));
}

#[test]
fn pins_overrides_components_and_proxy() {
    let dir = fixture();
    let root = dir.path();
    compare(root, false, "", true);
    for name in [
        "RUSTC",
        "RUSTC_WRAPPER",
        "RUSTC_WORKSPACE_WRAPPER",
        "RUSTUP_TOOLCHAIN",
    ] {
        compare(root, false, name, false);
    }
    let proxy = root.join("proxy");
    fs::create_dir(&proxy).unwrap();
    tool(
        &proxy.join("rustup"),
        r#"[ "$*" = 'which --toolchain 1.2.3 rustc' ] || exit 8
echo "$HOME/bin/rustc""#,
    );
    fs::hard_link(proxy.join("rustup"), proxy.join("rustc")).unwrap();
    compare(root, false, "", true);
    fs::remove_file(root.join("bin/clippy-driver")).unwrap();
    compare(root, false, "", false);
    tool(&root.join("outside"), "echo 'clippy 1'");
    symlink(root.join("outside"), root.join("bin/clippy-driver")).unwrap();
    compare(root, false, "", false);
    tool(&root.join("bin/cargo"), "echo 'cargo 0.1.0 (wrong)'");
    compare(root, false, "", false);
    tool(&root.join("bin/rustc"), "echo 'release: 9.0.0'");
    compare(root, false, "", false);
    tool(&proxy.join("rustup"), "exit 1");
    compare(root, false, "", false);
    fs::write(
        root.join("rust-toolchain.toml"),
        "[toolchain]\nchannel = \"stable\"\n",
    )
    .unwrap();
    compare(root, false, "", false);
}

#[test]
fn direct_locked_dependencies() {
    let dir = fixture();
    let root = dir.path();
    let valid = json!({"packages":[
        {"name":"careerbrew-xtask","dependencies":[{"name":"serde","features":["derive"],"req":"=1.0.229"}]},
        {"name":"careerbrew-exercises","dependencies":[{"name":"hashlink","req":"=0.12.2"}]}
    ]});
    let data = root.join("metadata");
    fs::write(&data, valid.to_string()).unwrap();
    compare(root, true, "", true);
    for (index, name, value) in [
        (0, "features", json!([])),
        (0, "req", json!("^1.0")),
        (0, "target", json!("some-platform")),
        (1, "kind", json!("dev")),
        (1, "req", json!("=0.12.1")),
    ] {
        let mut invalid = valid.clone();
        invalid["packages"][index]["dependencies"][0][name] = value;
        fs::write(&data, invalid.to_string()).unwrap();
        compare(root, true, "", false);
    }
    fs::write(&data, "{").unwrap();
    compare(root, true, "", false);
}

// Run the full entrypoints in a separate checkout per case. The PATH contains
// only the selected system utilities and the stubs owned by this checkout.
fn stub(path: &Path, body: &str) {
    fs::write(path, format!("#!/bin/sh\nset -eu\n{body}\n")).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
}

fn installed() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    for folder in [
        "bin",
        "proxy",
        "scripts",
        "src/careerbrew/jobs",
        "web/dist",
        "config",
        ".metrics",
        "private",
    ] {
        fs::create_dir_all(root.join(folder)).unwrap();
    }
    for path in [
        ".git",
        "Cargo.toml",
        "pyproject.toml",
        "config/models.yaml",
        "web/dist/index.html",
        "calls",
    ] {
        fs::write(root.join(path), "").unwrap();
    }
    for name in [
        "scripts/doctor.sh",
        "scripts/telemetry-install.sh",
        "scripts/setup.sh",
        "scripts/rust-readiness.sh",
        "scripts/build-native.sh",
        "scripts/publish-native.sh",
        "scripts/checksum.sh",
        "rust-toolchain.toml",
    ] {
        fs::copy(source.join(name), root.join(name)).unwrap();
    }
    let bin = root.join("bin");
    for name in [
        "dirname", "basename", "sed", "grep", "awk", "readlink", "mkdir", "chmod", "date", "find",
        "mv", "cp", "rm", "bash", "cat", "touch", "shasum", "ln", "rmdir", "sleep", "mktemp",
    ] {
        let found = Command::new("/bin/sh")
            .env("PATH", "/usr/bin:/bin")
            .args(["-c", "command -v \"$1\"", "sh", name])
            .output()
            .unwrap();
        assert!(found.status.success(), "{name}");
        symlink(
            String::from_utf8(found.stdout).unwrap().trim(),
            bin.join(name),
        )
        .unwrap();
    }
    for name in ["git", "gitleaks", "uv"] {
        stub(&bin.join(name), "exit 0");
    }
    stub(&bin.join("node"), "echo v22.13.0");
    stub(&bin.join("curl"), "exit 1");
    for (name, version) in [
        (
            "rustc",
            "rustc 1.100.1\nrelease: 1.100.1\nhost: fixture-host",
        ),
        ("rustfmt", "rustfmt 1.10.0"),
        ("clippy-driver", "clippy 0.1.100"),
    ] {
        tool(
            &bin.join(name),
            &format!("echo \"{name} $*\" >> calls\necho '{version}'"),
        );
    }
    stub(&root.join("proxy/cargo"), "echo decoy >> calls; exit 99");
    stub(
        &bin.join("cargo"),
        r#"echo "cargo $* auto=${RUSTUP_AUTO_INSTALL-unset}" >> calls
[ "$RUSTUP_AUTO_INSTALL" = 0 ]
case "$*" in
  --version) echo 'cargo 1.100.1 (fixture)' ;;
  fetch | "fetch --locked") ;;
  'run --quiet --locked --offline -p careerbrew-xtask --bin offline-doctor') exec "$OFFLINE_DOCTOR" ;;
  'build --release --locked --manifest-path crates/example/Cargo.toml --target fixture-host')
    made="$CARGO_TARGET_DIR/fixture-host/release"
    mkdir -p "$made"
    printf '#!/bin/sh\nexit 0\n' >"$made/careerbrew-native"
    chmod +x "$made/careerbrew-native" ;;
  'metadata --locked --offline --no-deps --format-version 1')
    [ "$#" = 6 ] && [ "$1" = metadata ] && [ "$2" = --locked ] &&
      [ "$3" = --offline ] && [ "$4" = --no-deps ] &&
      [ "$5" = --format-version ] && [ "$6" = 1 ] || exit 99
    echo "$METADATA"
    exit "$CARGO_EXIT" ;;
  *) exit 99 ;;
esac"#,
    );
    dir
}

const SCRIPT_SECONDS: u64 = 120;
const READY: &str = "Rust 1.100.1 compiler, Cargo, rustfmt and Clippy installed";
const DISCOVERY: &str = "rustup which --toolchain 1.100.1 rustc auto=0";
const CHECK: &str = "scripts/rust-readiness.sh";
const DOCTOR: &str = "scripts/doctor.sh";
const SERDE_OK: &str = "ok    native Serde derive dependency (locked, offline)";

fn run_script(root: &Path, script: &str, env: &[(&str, &str)], code: i32) -> (String, String) {
    use std::{process::Stdio, time::Duration};
    use wait_timeout::ChildExt;
    fs::write(root.join("calls"), "").unwrap();
    let mut child = Command::new("/bin/bash")
        .arg(script)
        .current_dir(root)
        .env_clear()
        .env("HOME", root)
        .env("PATH", format!("{0}/proxy:{0}/bin", root.display()))
        .env("OFFLINE_DOCTOR", env!("CARGO_BIN_EXE_offline-doctor"))
        .envs(env.iter().copied())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    if child
        .wait_timeout(Duration::from_secs(SCRIPT_SECONDS))
        .unwrap()
        .is_none()
    {
        child.kill().unwrap();
        child.wait().unwrap();
        panic!("{script} timed out");
    }
    let result = child.wait_with_output().unwrap();
    let stdout = String::from_utf8(result.stdout).unwrap();
    let stderr = String::from_utf8(result.stderr).unwrap();
    assert!(!stdout.contains("PRIVATE_CANARY") && !stderr.contains("PRIVATE_CANARY"));
    let calls = fs::read_to_string(root.join("calls")).unwrap();
    assert!(!calls.contains("decoy"), "{calls}");
    assert_eq!(
        result.status.code(),
        Some(code),
        "{script}\n{stdout}\n{stderr}\n{calls}"
    );
    (stdout, calls)
}

#[test]
fn reject_bad_pins_and_compiler_overrides_before_running_tools() {
    let dir = installed();
    let root = dir.path();
    let pin = root.join("rust-toolchain.toml");
    let original = fs::read_to_string(&pin).unwrap();
    for name in [
        "RUSTC",
        "RUSTC_WRAPPER",
        "RUSTC_WORKSPACE_WRAPPER",
        "RUSTUP_TOOLCHAIN",
    ] {
        let (out, calls) = run_script(root, CHECK, &[(name, "different-tool")], 1);
        assert!(out.contains(name) && calls.is_empty(), "{out} {calls}");
    }
    for bad in [
        "[toolchain]\nchannel = \"stable\"\n".to_string(),
        format!("{original}\nchannel = \"1.98.0\"\n"),
        format!("{}\n[toolchain]\n", original.replace("[toolchain]\n", "")),
    ] {
        fs::write(&pin, bad).unwrap();
        let (out, calls) = run_script(root, CHECK, &[], 1);
        assert!(out.contains("pin") && calls.is_empty(), "{out} {calls}");
    }
}

#[test]
fn reject_missing_or_mismatched_tools_without_installing() {
    for (name, replacement, reason) in [
        ("rustc", "echo 'release: 1.98.0'", "release"),
        ("cargo", "echo 'cargo 1.98.0 (fixture)'", "Cargo"),
        ("rustfmt", "", "rustfmt"),
        ("clippy-driver", "", "clippy"),
        ("rustc", "", "compiler"),
    ] {
        let dir = installed();
        let root = dir.path();
        let path = root.join("bin").join(name);
        if replacement.is_empty() {
            fs::remove_file(path).unwrap();
        } else {
            stub(&path, replacement);
        }
        for forbidden in ["curl", "wget", "rustup"] {
            stub(
                &root.join("bin").join(forbidden),
                "echo forbidden >> calls; exit 99",
            );
        }
        let (out, calls) = run_script(root, CHECK, &[], 1);
        assert!(
            out.contains(reason) && !calls.contains("forbidden"),
            "{out} {calls}"
        );
        if name == "rustc" {
            assert!(calls.is_empty());
        }
    }
}

fn rustup_proxy(root: &Path, available: bool) {
    let manager = root.join("proxy/rustup");
    let compiler = root.join("proxy/rustc");
    stub(
        &manager,
        r#"echo "rustup $* auto=$RUSTUP_AUTO_INSTALL" >> calls
[ "${0##*/}" = rustup ]
[ "$*" = 'which --toolchain 1.100.1 rustc' ]
[ "$RUSTUP_AUTO_INSTALL" = 0 ]
[ -f available ] || exit 1
echo "$HOME/bin/rustc""#,
    );
    if available {
        fs::write(root.join("available"), "").unwrap();
        fs::hard_link(manager, compiler).unwrap();
    } else {
        symlink(manager, compiler).unwrap();
    }
}

#[test]
fn resolve_only_installed_rustup_tools_and_stop_doctor_on_refusal() {
    for available in [true, false] {
        let dir = installed();
        let root = dir.path();
        rustup_proxy(root, available);
        let (out, calls) = run_script(root, CHECK, &[], i32::from(!available));
        assert_eq!(calls.lines().next(), Some(DISCOVERY));
        if available {
            assert!(out.contains(READY) && calls.contains("rustc -Vv"));
        } else {
            assert_eq!(calls.trim(), DISCOVERY);
            let (out, calls) = run_script(root, DOCTOR, &[], 1);
            assert_eq!(calls.trim(), DISCOVERY);
            assert!(
                out.contains("Rust 1.100.1 toolchain is not installed") && !out.contains(READY)
            );
        }
    }
}

#[test]
fn setup_fetches_only_after_verification_and_obeys_skip() {
    let dir = installed();
    let root = dir.path();
    for path in [DOCTOR, "scripts/install-launcher.sh"] {
        stub(&root.join(path), "exit 0");
    }
    assert!(run_script(root, CHECK, &[], 0).0.contains(READY));
    for skip in ["0", "1"] {
        let (_, calls) = run_script(root, "scripts/setup.sh", &[("SETUP_SKIP_DEPS", skip)], 0);
        let mut expected = vec![
            "rustc -Vv",
            "cargo --version auto=0",
            "rustfmt --version",
            "clippy-driver --version",
        ];
        if skip == "0" {
            expected.push("cargo fetch auto=0");
        }
        assert_eq!(calls.lines().collect::<Vec<_>>(), expected);
    }
    // What the build reads: a fixed content key, and each listed input.
    stub(&root.join("scripts/input-key.sh"), "echo fixture-key");
    let script = fs::read_to_string(root.join("scripts/build-native.sh")).unwrap();
    fs::write(root.join("Cargo.lock"), "").unwrap();
    let listed = script.split_once("sources=(").unwrap().1;
    for input in listed.split_once(')').unwrap().0.split_whitespace() {
        let path = root.join(input);
        if !path.exists() {
            fs::create_dir_all(&path).unwrap();
        }
    }
    fs::write(
        root.join("scripts/rust-shipped-crates.txt"),
        "# synthetic shipped crate\ncrates/example\n",
    )
    .unwrap();
    let (_, default_calls) = run_script(root, "scripts/setup.sh", &[], 0);
    let (output, skip_calls) =
        run_script(root, "scripts/setup.sh", &[("SETUP_SKIP_RELEASE", "1")], 0);
    assert!(skip_calls.contains("cargo fetch auto=0"));
    assert!(output.contains("release CLI build skipped"));
    assert_eq!(
        default_calls,
        format!(
            "{skip_calls}rustc -Vv\ncargo --version auto=0\nrustfmt --version\nclippy-driver --version\nrustc -vV\ncargo build --release --locked --manifest-path crates/example/Cargo.toml --target fixture-host auto=0\ncargo fetch --locked auto=0\n"
        )
    );
    stub(&root.join("bin/rustc"), "echo 'release: 1.98.0'");
    assert!(run_script(root, "scripts/setup.sh", &[], 1).1.is_empty());
}

#[test]
fn setup_works_without_python_and_tells_mac_users_how_to_install_node() {
    let dir = installed();
    let root = dir.path();
    for path in ["pyproject.toml", "bin/uv", "bin/node"] {
        fs::remove_file(root.join(path)).unwrap();
    }
    fs::write(root.join("web/package.json"), "{}").unwrap();
    let (out, calls) = run_script(root, "scripts/setup.sh", &[], 1);
    assert!(out.trim().ends_with("(brew install node)."), "{out}");
    assert_eq!(out.lines().count(), 1);
    assert!(calls.is_empty(), "{calls}");

    stub(&root.join("bin/node"), "echo v22.13.0");
    stub(&root.join("bin/npm"), r#"echo "npm $*" >> ../calls"#);
    stub(&root.join(DOCTOR), "exit 0");
    stub(&root.join("scripts/install-launcher.sh"), r#"[ "$#" = 0 ]"#);
    let (out, calls) = run_script(root, "scripts/setup.sh", &[("SETUP_SKIP_RELEASE", "1")], 0);
    assert!(calls.contains("npm ci --no-audit --no-fund"), "{calls}");
    assert!(calls.contains("npm run build"), "{calls}");
    assert!(!out.contains("Ready."), "{out}");
    assert_eq!(out.lines().last(), Some("The careerbrew command is not installed yet. Run scripts/native-program.sh then scripts/install-launcher.sh."));
}

#[test]
fn setup_repairs_legacy_launchers_after_a_move() {
    let dir = installed();
    let root = dir.path();
    fs::remove_file(root.join("Cargo.toml")).unwrap();
    stub(&root.join(DOCTOR), "exit 0");
    stub(&root.join("scripts/install-launcher.sh"), r#"[ "$#" = 0 ]"#);
    stub(&root.join("bin/uv"), r#"printf 'uv %s\n' "$*" >> calls"#);
    let bin = root.join(".venv/bin");
    fs::create_dir_all(&bin).unwrap();
    let launcher = bin.join("careerbrew");
    fs::write(&launcher, "#!/nonexistent/old-checkout/.venv/bin/python\n").unwrap();
    let (out, calls) = run_script(root, "scripts/setup.sh", &[], 0);
    assert!(
        out.contains("venv scripts point at an old folder: reinstalling"),
        "{out}"
    );
    assert_eq!(calls, "uv sync\nuv sync --reinstall\n");

    fs::write(launcher, format!("#!{}\n", bin.join("python").display())).unwrap();
    let (_, calls) = run_script(root, "scripts/setup.sh", &[], 0);
    assert_eq!(calls, "uv sync\n");
}

#[test]
fn doctor_dispatches_exactly_one_locked_offline_metadata_call_after_verification() {
    let dir = installed();
    let root = dir.path();
    // The doctor's native program check passes (crates/cbcli/tests/map_native_build.rs covers it).
    fs::create_dir_all(root.join("target/release")).unwrap();
    stub(&root.join("target/release/careerbrew-native"), "exit 1");
    stub(&root.join("scripts/build-native.sh"), "exit 0");
    for case in [
        "good",
        "wrong-version",
        "missing-derive",
        "malformed",
        "cargo-error",
    ] {
        let mut dep = json!({"name":"serde","req":"=1.0.229","features":["derive"],"kind":null});
        if case == "wrong-version" {
            dep["req"] = json!("^1.0");
        }
        if case == "missing-derive" {
            dep["features"] = json!([]);
        }
        let metadata = if case == "malformed" {
            "not-json".into()
        } else {
            json!({"packages":[{"name":"careerbrew-xtask","dependencies":[dep]}]}).to_string()
        };
        let cargo_exit = if case == "cargo-error" { "7" } else { "0" };
        let (out, calls) = run_script(
            root,
            DOCTOR,
            &[("METADATA", &metadata), ("CARGO_EXIT", cargo_exit)],
            i32::from(case != "good"),
        );
        assert!(out.contains(READY) && !out.contains("toolchain is not installed"));
        assert_eq!(
            calls
                .lines()
                .filter(|line| line.starts_with("cargo "))
                .collect::<Vec<_>>(),
            [
                "cargo --version auto=0",
                "cargo run --quiet --locked --offline -p careerbrew-xtask --bin offline-doctor auto=0",
                "cargo --version auto=0",
                "cargo metadata --locked --offline --no-deps --format-version 1 auto=0"
            ]
        );
        if case == "good" {
            assert!(out.contains(SERDE_OK));
        } else {
            for part in [
                "FAIL  native Serde derive dependency unavailable or incompatible -> fix:",
                "cargo fetch --locked",
                "doctor: 1 check(s) failed",
            ] {
                assert!(out.contains(part), "{case}: {out}");
            }
        }
    }
    stub(&root.join("bin/rustc"), "echo 'release: 1.98.0'");
    let (out, calls) = run_script(root, DOCTOR, &[], 1);
    assert!(out.contains("Rust compiler release") && calls.is_empty());
}

#[test]
fn doctor_checks_node_boundaries_and_only_reports_personal_ops_flags() {
    for (version, role, pdf, status, node_ok) in [
        (
            "v22.11.0",
            "personal",
            false,
            Some([false, false, false]),
            false,
        ),
        ("v22.13.0", "personal", true, Some([true, true, true]), true),
        (
            "v23.3.0",
            "personal",
            true,
            Some([true, true, false]),
            false,
        ),
        ("v23.4.0", "personal", true, Some([true, false, true]), true),
        ("v24.0.0", "personal", false, None, true),
        ("v22.13.0", "corporate", false, None, true),
    ] {
        let dir = installed();
        let root = dir.path();
        fs::remove_file(root.join("Cargo.toml")).unwrap();
        stub(
            &root.join("bin/node"),
            &format!("[ \"$1\" = --version ] && echo {version}"),
        );
        if pdf {
            stub(&root.join("bin/pdftotext"), "exit 0");
        }
        let (response, exit, summary) = match status {
            Some([installed, head_matches, node_ok]) => {
                let ok = installed && head_matches && node_ok;
                let prefix = if ok { "ok    " } else { "note  " };
                let reply = json!({"installed":installed,"head_matches":head_matches,"node_ok":node_ok,"home":"PRIVATE_CANARY"});
                (
                    reply.to_string(),
                    i32::from(!ok),
                    format!(
                        "{prefix}career-ops installed={installed} head_matches={head_matches} node_ok={node_ok}"
                    ),
                )
            }
            None => (
                "unavailable".into(),
                2,
                "note  career-ops status unavailable".into(),
            ),
        };
        fs::create_dir_all(root.join("target/release")).unwrap();
        stub(
            &root.join("target/release/careerbrew-native"),
            &format!(
                r#"case "$*" in
  'machine show') echo 'role: {role}' ;;
  'ops status --json') echo ops >> calls; echo '{response}'; exit {exit} ;;
esac"#
            ),
        );
        let (out, calls) = run_script(root, DOCTOR, &[], i32::from(!node_ok));
        let message = if node_ok {
            "ok    Node 22.13+"
        } else {
            "FAIL  Node missing or unsupported -> fix: install Node 22.13+"
        };
        assert!(out.contains(message), "{out}");
        if role == "corporate" {
            assert!(
                calls.is_empty() && !out.contains("pdftotext") && !out.contains("career-ops"),
                "{out}"
            );
        } else {
            assert_eq!(calls.trim(), "ops");
            let pdf_message = if pdf {
                "ok    pdftotext installed"
            } else {
                "pdftotext missing for PDF intake -> fix: brew install poppler"
            };
            assert!(out.contains(pdf_message) && out.contains(&summary), "{out}");
        }
    }
}

#[test]
fn doctor_reports_only_safe_build_reasons() {
    let dir = installed();
    let root = dir.path();
    let tmp = root.join("scratch");
    fs::create_dir(&tmp).unwrap();
    fs::create_dir(root.join(".claude")).unwrap();
    stub(
        &root.join("bin/cargo"),
        r#"case "$*" in
  --version) echo 'cargo 1.100.1 (fixture)'; exit 0 ;;
  *offline-doctor) probe=offline-doctor ;;
  *deployment-doctor*) probe=deployment-doctor ;;
  *) exit 99 ;;
esac
if [ -f /dev/fd/2 ]; then
  mode=$(/usr/bin/stat -Lc %a /dev/fd/3 3>&2 2>/dev/null || /usr/bin/stat -Lf %Lp /dev/fd/2)
  folder=$(/usr/bin/stat -c %a "$TMPDIR"/doctor.* 2>/dev/null || /usr/bin/stat -f %Lp "$TMPDIR"/doctor.*)
  echo "$folder/$mode" >> modes
fi
printf '%s\n' '/synthetic/PRIVATE_CANARY_path/src.rs' 'PRIVATE_CANARY_user' \
  '42 | let key = "PRIVATE_CANARY_key";' "$DIAGNOSTIC" >&2
if [ "$probe" = "$STOP" ]; then kill -TERM "$DOCTOR_PID"; exit 101; fi
if [ "$probe" = "$FAIL_PROBE" ]; then exit 101; fi
echo "ok    $probe""#,
    );
    let path = root.join(DOCTOR);
    let source = fs::read_to_string(&path).unwrap();
    fs::write(&path, format!("export DOCTOR_PID=$$\n{source}")).unwrap();
    let run = |probe: &str, diagnostic: &str, stop: &str, status| {
        let (out, _) = run_script(
            root,
            DOCTOR,
            &[
                ("SETUP_SKIP_RELEASE", "1"),
                ("TMPDIR", tmp.to_str().unwrap()),
                ("FAIL_PROBE", probe),
                ("STOP", stop),
                ("DIAGNOSTIC", diagnostic),
            ],
            status,
        );
        assert!(fs::read_dir(&tmp).unwrap().next().is_none());
        out
    };

    let good = run("", "", "", 0);
    assert_eq!(
        fs::read_to_string(root.join("modes")).unwrap(),
        "700/600\n700/600\n"
    );
    assert!(good.contains("ok    offline-doctor\n") && good.contains("ok    deployment-doctor\n"));
    assert_eq!(good, run("", "error[E0308]: ignored warning", "", 0));

    for (probe, label, args) in [
        ("offline-doctor", "native dependency", ""),
        (
            "deployment-doctor",
            "deployed commands",
            " -- check ~/.config/agentbrew/state.yaml ~/.config/agentbrew/manifest.json .",
        ),
    ] {
        let command =
            format!("cargo run --locked --offline -p careerbrew-xtask --bin {probe}{args}");
        for (diagnostic, reason, fix) in [
            ("error: linker `cc` not found\nerror[E0308]: mismatched types\nerror[E0123]: second", "Rust error E0308", command.as_str()),
            ("error: cannot update the lock file /synthetic/Cargo.lock because --locked was passed to prevent this", "lock file out of date", "cargo check --offline"),
            ("error: failed to download `PACKAGE_CANARY v1.0.0`\n\nCaused by:\n  attempting to make an HTTP request, but --offline was specified", "package missing locally", "cargo fetch --locked"),
            ("error: no matching package named `PACKAGE_CANARY` found\nlocation searched: crates.io index\nnote: offline mode (via `--offline`) can sometimes cause surprising resolution failures", "package missing locally", "cargo fetch --locked"),
            ("error: linker `cc` not found", "linker missing", "install the system linker"),
            ("thread 'main' (42) panicked at src/main.rs:2:3:", "program stopped after build", "RUST_BACKTRACE=1"),
            ("error[E03080]: invalid\nerror[X]: invalid", "unknown failure", command.as_str()),
        ] {
            let out = run(probe, diagnostic, "", 1);
            let expected = format!("FAIL  {label} check crashed (exit 101): {reason} -> fix: {fix}");
            assert!(out.lines().any(|line| line.starts_with(&expected)), "{out}");
            assert_eq!(out.matches("cargo fetch").count(), usize::from(fix == "cargo fetch --locked"));
            assert!(!out.contains("PACKAGE_CANARY") && !out.contains("E03080") && !out.contains("error[X]"));
        }
        run("", "", probe, 143);
    }

    // Plant the old stderr discard in the fixture. The same diagnosis must disappear.
    let (before, rest) = source.split_once("run_doctor() {").unwrap();
    let (_, after) = rest.split_once("\n}\n").unwrap();
    fs::write(&path, format!(r#"{before}run_doctor() {{
  reason="unknown failure"
  fix=""
  out=$("$RUST_READY_BIN/cargo" run --quiet --locked --offline -p careerbrew-xtask --bin "$@" 2>/dev/null)
  code=$?
}}
{after}"#)).unwrap();
    assert_eq!(good, run("", "", "", 0));
    assert!(!run("offline-doctor", "error[E0308]: mismatch", "", 1).contains("Rust error E0308"));
}

#[test]
fn doctor_handles_storage_and_resolution_failures() {
    // Replay the reviewed script when its commit is available (full CI checkout).
    // Source archives and shallow clones still exercise every case on the current script.
    let previous = Command::new("git")
        .args([
            "show",
            "e1566091093888578be9bc97a4ea12abadfa9ea2:scripts/doctor.sh",
        ])
        .output()
        .ok()
        .filter(|output| output.status.success());
    let current = include_bytes!("../../scripts/doctor.sh").as_slice();
    for (script, fixed) in previous
        .iter()
        .map(|p| (p.stdout.as_slice(), false))
        .chain([(current, true)])
    {
        for (fault, diagnostic, expected) in [
            ("disk", "error: failed to download `PACKAGE_CANARY v1.0.0`\n\nCaused by:\n  failed to unpack package `PACKAGE_CANARY v1.0.0`\n\nCaused by:\n  No space left on device (os error 28)", "unknown failure"),
            ("lock", "error: cannot create the lock file /synthetic/Cargo.lock because --locked was passed to prevent this\nhelp: to generate the lock file without accessing the network, remove the --locked flag and use --offline instead.", "lock file missing -> fix: cargo generate-lockfile --offline"),
            ("removed", "error[E0308]: mismatched types", "unknown failure"),
            ("link", "error[E0308]: mismatched types", "unknown failure"),
            ("mktemp", "error[E0308]: mismatched types", "unknown failure"),
        ] {
            let dir = installed();
            let root = dir.path();
            let tmp = root.join("scratch");
            fs::create_dir(&tmp).unwrap();
            fs::create_dir(root.join(".claude")).unwrap();
            fs::write(root.join(DOCTOR), [b"exec 2>errors\n".as_slice(), script].concat()).unwrap();
            if fault == "mktemp" {
                fs::remove_file(root.join("bin/mktemp")).unwrap();
                stub(&root.join("bin/mktemp"), "echo attempt >> calls; echo PRIVATE_CANARY >&2; exit 1");
            }
            stub(&root.join("bin/cargo"), r#"case "$*" in
  --version) echo 'cargo 1.100.1 (fixture)'; exit 0 ;;
  *offline-doctor)
    if [ "$FAULT" = removed ]; then
      for item in "$TMPDIR"/doctor.*; do
        if [ -d "$item" ]; then rm -f "$item"/*; rmdir "$item"; else rm -f "$item"; fi
      done
      rmdir "$TMPDIR"
    elif [ "$FAULT" = link ]; then
      for item in "$TMPDIR"/doctor.*; do
        if [ -d "$item" ]; then item="$item/deployment-doctor"; else rm -f "$item"; fi
        ln -s "$PWD/sentinel" "$item"
      done
    fi
    echo 'ok    offline-doctor'; exit 0 ;;
  *deployment-doctor*) echo ran >> calls ;;
  *) exit 99 ;;
esac
printf '%s\n' "$DIAGNOSTIC" '/synthetic/PRIVATE_CANARY/src.rs' 'PRIVATE_CANARY_user' \
  '42 | let key = "PRIVATE_CANARY_key";' >&2
exit 101"#);
            let (out, calls) = run_script(root, DOCTOR, &[
                ("SETUP_SKIP_RELEASE", "1"),
                ("TMPDIR", tmp.to_str().unwrap()),
                ("FAULT", fault),
                ("DIAGNOSTIC", diagnostic),
            ], 1);
            let errors = fs::read_to_string(root.join("errors")).unwrap();
            assert!(!errors.contains("PRIVATE_CANARY"));
            if !fixed {
                match fault {
                    "disk" => assert!(out.contains("package missing locally")),
                    "lock" => assert!(out.contains("lock file out of date")),
                    "removed" => assert!(!calls.contains("ran") && errors.contains(tmp.to_str().unwrap())),
                    "mktemp" => assert_eq!(calls.matches("attempt").count(), 2),
                    "link" => assert!(root.join("sentinel").exists()),
                    _ => unreachable!(),
                }
            }
            let safe = out.contains("ok    offline-doctor")
                && calls.contains("ran")
                && !root.join("sentinel").exists()
                && calls.matches("attempt").count() <= 1
                && !errors.contains(tmp.to_str().unwrap())
                && !out.contains(tmp.to_str().unwrap())
                && out.contains(&format!("deployed commands check crashed (exit 101): {expected}"));
            assert_eq!(safe, fixed, "{fault}");
        }
    }
}
