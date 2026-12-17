use serde_json::json;
use std::{
    fs,
    os::unix::fs::{symlink, PermissionsExt},
    path::Path,
    process::{Command, Output},
};
fn root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap()
}
fn run(dir: &Path, args: &[&str], native: bool, fail: &str) -> Output {
    let mut cmd = if native {
        let mut c = Command::new(env!("CARGO_BIN_EXE_careerbrew-xtask"));
        c.args(["migration", "records"]);
        c
    } else {
        let mut c = Command::new("bash");
        c.arg(root().join("scripts/migration-records.sh"));
        c
    };
    cmd.current_dir(dir)
        .env_clear()
        .env(
            "PATH",
            format!("{}:{}", dir.display(), std::env::var("PATH").unwrap()),
        )
        .env("HOME", dir)
        .env("MIGRATION_RECORDS_ROOT", dir)
        .env("FAIL", fail)
        .args(args)
        .output()
        .unwrap()
}
fn compare(dir: &Path, args: &[&str], code: i32) {
    let reference = run(dir, args, false, "");
    assert_eq!(reference.status.code(), Some(code), "{reference:?}");
    assert_eq!(run(dir, args, true, ""), reference, "{args:?}")
}
fn stub(dir: &Path, name: &str, body: &str) {
    let file = dir.join(name);
    fs::write(&file, format!("#!/bin/sh\nset -eu\n{body}\n")).unwrap();
    fs::set_permissions(file, fs::Permissions::from_mode(0o755)).unwrap();
}
#[test]
fn jobs_and_invalid_arguments() {
    compare(root(), &["steps"], 0);
    compare(root(), &["matrix", "", "false"], 0);
    compare(root(), &["matrix", "rust-14 rust-03", "true"], 0);
    for args in [
        &["matrix", "rust-99", "false"][..],
        &["matrix", "rust-14;id", "false"],
        &["matrix", "rust-14", "yes"],
        &["run", "rust-14", "0", "/tmp/x"],
        &["run", "rust-14", "30", "relative"],
        &["run", "rust-14", "30", root().to_str().unwrap()],
        &["run", "rust-99", "30", "/tmp/x"],
        &["fetch", "abc"],
        &["fetch", "--dir", "/no/such/folder"],
    ] {
        compare(root(), args, 2);
    }
}
#[test]
fn local_artifacts_and_invalid_inputs() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let input = dir.join("incoming");
    fs::create_dir(&input).unwrap();
    let args = ["fetch", "--dir", "incoming"];
    compare(dir, &args, 2);
    for name in ["migration-rust-14", "migration-rust-14-macos-15"] {
        let folder = input.join(name);
        fs::create_dir(&folder).unwrap();
        for key in ["baseline", "verify", "measure", "decide"] {
            fs::write(folder.join(format!("{key}.json")),json!({"schema":format!("careerbrew-migration-{key}-v1"),"step":"rust-14","passed":!name.ends_with("15"),"decision":"keep-python","reasons":["noise-floor-missing"]}).to_string()).unwrap();
        }
    }
    compare(dir, &args, 0);
    let dest = dir.join(".metrics/migration/rust-14");
    let from = input.join("migration-rust-14");
    fs::remove_file(from.join("measure.json")).unwrap();
    let out = run(dir, &args, true, "");
    assert!(out.status.success());
    assert!(!dest.join("measure.json").exists());
    assert!(dest.join("macos-15/measure.json").is_file());
    let before = fs::read(dest.join("verify.json")).unwrap();
    fs::write(from.join("trace.zip"), "unexpected").unwrap();
    compare(dir, &args, 2);
    fs::remove_file(from.join("trace.zip")).unwrap();
    symlink("verify.json", from.join("measure.json")).unwrap();
    compare(dir, &args, 2);
    fs::remove_file(from.join("measure.json")).unwrap();
    fs::write(
        from.join("verify.json"),
        r#"{"schema":"careerbrew-migration-verify-v1","step":"rust-13"}"#,
    )
    .unwrap();
    compare(dir, &args, 2);
    assert_eq!(fs::read(dest.join("verify.json")).unwrap(), before);
}
#[test]
fn workflow_origin_before_download() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    stub(
        dir,
        "gh",
        r#"
case "$2" in
 */artifacts) echo 'migration-rust-14'; echo 'foreign' ;;
 */runs/42) echo ".github/workflows/migration-measure.yml workflow_dispatch $FAIL" ;;
 download) test "$5" = migration-rust-14; mkdir -p "$7"; echo '{"schema":"careerbrew-migration-verify-v1","step":"rust-14","passed":true}' >"$7/verify.json" ;;
 *) exit 2 ;;
esac"#,
    );
    for flag in ["false", "true"] {
        let args = ["fetch", "42"];
        let reference = run(dir, &args, false, flag);
        assert_eq!(reference.status.success(), flag == "true", "{reference:?}");
        assert_eq!(run(dir, &args, true, flag), reference);
        assert_eq!(
            dir.join(".metrics/migration/rust-14/verify.json").exists(),
            flag == "true"
        )
    }
}

#[test]
fn measurement_order_and_failures() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fs::create_dir_all(dir.join("xtask/src")).unwrap();
    fs::copy(
        root().join("xtask/src/measure.rs"),
        dir.join("xtask/src/measure.rs"),
    )
    .unwrap();
    stub(
        dir,
        "cargo",
        r#"
echo "$*" >> calls
case "$1" in
  build) exit 0 ;;
  metadata) echo '{"packages":[{"name":"example","targets":[{"kind":["bin"],"name":"live-component"},{"kind":["bin"],"name":"web-component"}]}]}'; exit 0 ;;
esac
action=$3
for last do :; done
case "$action" in
  verify) echo '{"passed":true}' > "$last" ;;
  decide) echo '{"decision":"keep-python","reasons":["noise"]}' > "$last"; exit 1 ;;
  *) echo '{}' > "$last" ;;
esac
if [ "$action" = "$FAIL" ]; then exit 1; fi
exit 0"#,
    );
    let target = dir.join("results");
    for (step, fail) in [
        ("rust-14", ""),
        ("rust-14", "baseline"),
        ("rust-14", "measure"),
        ("rust-25", ""),
    ] {
        let invoke = |native| {
            let result = run(
                dir,
                &["run", step, "2", target.to_str().unwrap()],
                native,
                fail,
            );
            assert_eq!(result.status.success(), fail.is_empty(), "{result:?}");
            let calls = fs::read_to_string(dir.join("calls")).unwrap();
            assert!(calls.contains("build --locked --release -p example --bins"));
            assert!(calls.contains("--pairs 2 --test-allow-few-pairs"));
            let helper = "build --locked --release -p careerbrew-cli --bin careerbrew-native";
            assert_eq!(
                calls.lines().filter(|line| *line == helper).count(),
                usize::from(step == "rust-25")
            );
            if step == "rust-25" {
                assert!(
                    calls.find(helper).unwrap() < calls.find("xtask migration verify ").unwrap()
                );
            }
            fs::remove_file(dir.join("calls")).unwrap();
            fs::remove_dir_all(&target).unwrap();
            (result, calls)
        };
        assert_eq!(invoke(false), invoke(true));
    }
}
