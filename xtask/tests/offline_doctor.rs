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
    'metadata --locked --offline --no-deps --format-version 1') cat metadata ;;
    *) exit 9 ;;
esac"#,
    );
    tool(&root.join("bin/rustfmt"), "echo 'rustfmt 1'");
    tool(&root.join("bin/clippy-driver"), "echo 'clippy 1'");
    dir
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
