//! `data set` on the profile, with Python's answers recorded (#2088).
mod common;
#[path = "common/oracle.rs"]
mod oracle;
#[path = "common/seed.rs"]
pub mod seed;

use common::*;
use oracle::assert_same;
use seed::prepare_setup;
use std::fs;

const NOW: &str = "2026-11-20T09:00:00";
const PROFILE: &str = "# Keep this comment\nname: Old Name # name note\nemployer: Old Employer\nother: {nested: kept}\n";
const PLAIN: (&str, &str) = (".plaintext", "");

fn home(id: &'static str, profile: &'static str) -> Home {
    let files: &[(&str, &str)] = Box::leak(Box::new([PLAIN, ("profile.yaml", profile)]));
    prepare_setup(&Setup {
        id,
        cli: &[],
        files,
    })
}

fn set(home: &Home, fields: &[&str], label: &str) {
    let mut args = vec!["data", "set", "profile.yaml"];
    args.extend(fields);
    assert_same(home, &args, true, label);
}

/// A program that a hand-written case starts, with no model.
fn program(home: &Home, args: &[&str]) -> std::process::Command {
    let mut command = std::process::Command::new(common::BIN);
    base(&mut command, home);
    command.env("CAREERBREW_LLM", "off").args(args);
    command
}

/// The recording holds no standard error, and a refused command records nothing.
fn run(home: &Home, args: &[&str]) -> std::process::Output {
    program(home, args).output().unwrap()
}

/// A stand-in for the binary that passes on only what the web action needs.
fn clean_program(home: &Home) -> std::path::PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let script = format!(
        r#"#!/bin/sh
exec /usr/bin/env -i PATH=/usr/bin:/bin HOME='{}' CAREERBREW_HOME='{}' \
  CAREERBREW_KEY_FILE='{}' CAREERBREW_NOW='{NOW}' CAREERBREW_LLM=off DO_NOT_TRACK=1 \
  CAREERBREW_NATIVE_VIA="$CAREERBREW_NATIVE_VIA" \
  CAREERBREW_NATIVE_STDOUT_TTY="$CAREERBREW_NATIVE_STDOUT_TTY" \
  ${{CAREERBREW_OWNER_PROOF:+CAREERBREW_OWNER_PROOF="$CAREERBREW_OWNER_PROOF"}} '{}' "$@"
"#,
        home.home.display(),
        home.data.display(),
        home.key,
        common::BIN
    );
    let path = home.home.join("clean-native");
    fs::write(&path, script).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
    path
}

fn profile(home: &Home) -> String {
    fs::read_to_string(home.data.join("profile.yaml")).unwrap()
}

#[test]
fn profile_fields_are_set_as_python_sets_them() {
    strict(NOW);
    let plain = home("412-plain", PROFILE);
    for field in ["--name", "--employer"] {
        set(&plain, &[field, "SYNTHETIC-CANARY"], field);
    }
    set(
        &plain,
        &["--name=-Synthetic"],
        "a name that starts with a dash",
    );
    set(
        &plain,
        &["--employer=-Synthetic Employer"],
        "an employer that starts with a dash",
    );
    // No `.plaintext`: the write seals the file.
    let sealed = prepare_setup(&Setup {
        id: "412-sealed",
        cli: &[],
        files: &[("profile.yaml", PROFILE)],
    });
    set(
        &sealed,
        &["--name", "SYNTHETIC-CANARY"],
        "an encrypted folder",
    );
    let mut expected = PROFILE.to_owned();
    for (field, old) in [("name", "Old Name"), ("employer", "Old Employer")] {
        let secret = format!("SYNTHETIC-{}-CANARY", field.to_uppercase());
        let saved = run(
            &sealed,
            &[
                "data",
                "set",
                "profile.yaml",
                &format!("--{field}"),
                &secret,
            ],
        );
        assert!(saved.status.success());
        for output in [saved.stdout, saved.stderr] {
            assert!(!String::from_utf8_lossy(&output).contains(&secret));
        }
        let bytes = fs::read(sealed.data.join("profile.yaml")).unwrap();
        assert!(bytes.starts_with(careerbrew_vault::MAGIC));
        assert!(!String::from_utf8_lossy(&bytes).contains(&secret));
        let key = fs::read_to_string(&sealed.key).unwrap();
        let opened = careerbrew_vault::open(Some(key.trim()), &bytes).unwrap();
        let text = String::from_utf8(opened).unwrap();
        expected = expected.replace(old, &format!("{secret:?}"));
        assert_eq!(text, expected);
    }
    let empty = home(
        "412-empty",
        "name: # keep name comment\nemployer: null # keep employer comment\n",
    );
    set(
        &empty,
        &[
            "--name",
            "Synthetic Name",
            "--employer",
            "Synthetic Employer",
        ],
        "empty fields with comments",
    );
    let other = home("412-other", "name: Old\nemployer: Old\nsensitive: 1\n");
    set(
        &other,
        &["--name", "Synthetic Name"],
        "an invalid term list",
    );
    let corporate = prepare_setup(&Setup {
        id: "412-corporate",
        cli: &[],
        files: &[
            PLAIN,
            ("profile.yaml", "name: Old\nemployer: Old\n"),
            ("machine.yaml", "role: corporate\n"),
        ],
    });
    set(
        &corporate,
        &["--employer", "Synthetic Employer"],
        "corporate",
    );
}

#[test]
fn invalid_updates_keep_the_profile() {
    strict(NOW);
    let original = "name: Original\nemployer: Original\n";
    let plain = home("412-invalid", original);
    for (label, args) in [
        (
            "another file",
            vec!["other.yaml", "--name", "CANARY-INVALID"],
        ),
        ("an empty name", vec!["profile.yaml", "--name", ""]),
        (
            "a line break",
            vec!["profile.yaml", "--name", "line\nbreak"],
        ),
        ("no field", vec!["profile.yaml"]),
        (
            "one bad field of two",
            vec!["profile.yaml", "--name", "Valid", "--employer", ""],
        ),
    ] {
        let mut full = vec!["data", "set"];
        full.extend(args);
        assert_same(&plain, &full, true, label);
        assert_eq!(profile(&plain), original, "{label}");
    }
    for (id, text) in [
        ("412-broken", "name: [broken\n"),
        ("412-twice", "name: One\nname: Two\n"),
        ("412-anchor", "name: &shared One\nemployer: *shared\n"),
        ("412-block", "name: |\n  multiline\n"),
    ] {
        let shape = home(id, text);
        let args = ["data", "set", "profile.yaml", "--name", "Synthetic"];
        assert_same(&shape, &args, false, id);
        assert_eq!(profile(&shape), text, "{id}");
    }
}

/// Hand-written: with no Python, each profile the native writer cannot edit
/// fails and keeps its bytes.
#[test]
fn an_unsupported_profile_fails_without_python_and_is_kept() {
    strict(NOW);
    for (id, text) in [
        ("412-only-broken", "name: [broken\n"),
        ("412-only-twice", "name: One\nname: Two\n"),
        ("412-only-anchor", "name: &shared One\nemployer: *shared\n"),
        ("412-only-block", "name: |\n  multiline\n"),
    ] {
        let shape = home(id, text);
        let args = ["data", "set", "profile.yaml", "--name", "Synthetic"];
        let got = program(&shape, &args)
            .env("CAREERBREW_NATIVE_PYTHON", "/nonexistent/python")
            .output()
            .unwrap();
        assert!(!got.status.success(), "{id}: {got:?}");
        assert_eq!(profile(&shape), text, "{id}");
    }
}

/// Hand-written: Python also leaves its lock file here, so no answer matches.
#[test]
fn a_symlinked_profile_is_not_read_or_replaced() {
    strict(NOW);
    let linked = home("412-link", "name: unused\n");
    let outside = linked.home.join("outside.yaml");
    let link = linked.data.join("profile.yaml");
    fs::write(&outside, "name: outside\n").unwrap();
    fs::remove_file(&link).unwrap();
    std::os::unix::fs::symlink(&outside, &link).unwrap();
    let refused = run(
        &linked,
        &["data", "set", "profile.yaml", "--name", "synthetic"],
    );
    assert_eq!(refused.status.code(), Some(1));
    assert!(fs::symlink_metadata(&link).unwrap().is_symlink());
    assert_eq!(fs::read_to_string(&outside).unwrap(), "name: outside\n");
}

/// Hand-written: the answer of the web action is not a command's output.
#[test]
fn the_web_action_hides_the_values() {
    strict(NOW);
    let plain = home("412-web", PROFILE);
    let token = format!(
        r#"{{"token": "{}", "created": "{NOW}+00:00"}}"#,
        "a".repeat(43)
    );
    fs::create_dir_all(plain.data.join("day")).unwrap();
    fs::write(plain.data.join("day/web-token.json"), token).unwrap();
    std::env::set_var("HOME", &plain.home);
    std::env::set_var(
        "CAREERBREW_HOME",
        careerbrew_vault::test_home::marked(&plain.data),
    );
    std::env::set_var("CAREERBREW_KEY_FILE", &plain.key);
    std::env::set_var("CAREERBREW_NOW", NOW);
    std::env::set_var("CAREERBREW_NATIVE_BIN", clean_program(&plain));
    let web = |values: serde_json::Value| {
        let body = serde_json::json!({ "values": values });
        let answer = careerbrew_web::actions_run::post("/api/actions/data.set", &body);
        let answer = answer.expect("run here").expect("an answer");
        careerbrew_web::json::dumps(&answer)
    };
    for (values, exit) in [
        (
            serde_json::json!({"file": "profile.yaml", "name": "SYNTHETIC-CANARY"}),
            0,
        ),
        (
            serde_json::json!({"file": "profile.yaml", "employer": "-SYNTHETIC-CANARY"}),
            0,
        ),
        (
            serde_json::json!({"file": "wrong.yaml", "name": "SYNTHETIC-CANARY"}),
            1,
        ),
    ] {
        let shown = web(values);
        assert!(shown.contains(&format!("\"exit\": {exit}")), "{shown}");
        assert!(!shown.contains("SYNTHETIC-CANARY"), "{shown}");
    }
    assert_eq!(
        profile(&plain),
        "# Keep this comment\nname: \"SYNTHETIC-CANARY\" # name note\nemployer: \"-SYNTHETIC-CANARY\"\nother: {nested: kept}\n"
    );
}

/// Hand-written: standard error and a removed key are not in a recorded answer.
#[test]
fn errors_hide_values_and_a_keyless_write_keeps_the_file() {
    strict(NOW);
    let plain = home(
        "412-hand",
        "name: Old Name\nemployer: Old Employer\nother: kept\n",
    );
    let unknown = run(
        &plain,
        &["data", "set", "profile.yaml", "--unknown=SYNTHETIC-CANARY"],
    );
    assert!(!unknown.status.success());
    assert_ne!(
        unknown.status.code(),
        Some(64),
        "the native program answers"
    );
    assert!(!String::from_utf8_lossy(&unknown.stderr).contains("SYNTHETIC-CANARY"));
    let saved = run(
        &plain,
        &["data", "set", "profile.yaml", "--name", "SYNTHETIC-CANARY"],
    );
    assert!(saved.status.success());
    assert!(!String::from_utf8_lossy(&saved.stderr).contains("SYNTHETIC-CANARY"));

    fs::remove_file(plain.data.join(".plaintext")).unwrap();
    let args = ["data", "set", "profile.yaml", "--name", "Synthetic"];
    assert!(run(&plain, &args).status.success());
    let sealed = fs::read(plain.data.join("profile.yaml")).unwrap();
    assert!(sealed.starts_with(careerbrew_vault::MAGIC));
    fs::remove_file(&plain.key).unwrap();
    assert!(!run(&plain, &args).status.success());
    assert_eq!(fs::read(plain.data.join("profile.yaml")).unwrap(), sealed);
    assert!(!std::path::Path::new(&plain.key).exists());
}

/// Hold both writers at the lock so neither update can finish before the other starts.
#[test]
fn parallel_profile_writers_each_acknowledge_and_keep_their_own_change() {
    strict_here(NOW);
    let plain = home("412-parallel", PROFILE);
    let path = plain.data.join(".profile-set.lock");
    let lock = careerbrew_vault::lock::acquire_exact(&path).unwrap();
    let writers = [
        ("name", "Synthetic Name"),
        ("employer", "Synthetic Employer"),
    ]
    .map(|(field, value)| {
        let child = program(
            &plain,
            &["data", "set", "profile.yaml", &format!("--{field}"), value],
        )
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
        (field, child)
    });
    #[cfg(target_os = "linux")]
    for (_, child) in &writers {
        assert!(waiting_on_lock(child, &path));
    }
    drop(lock);
    for (field, child) in writers {
        let result = child.wait_with_output().unwrap();
        assert!(result.status.success(), "{result:?}");
        assert_eq!(
            String::from_utf8(result.stdout).unwrap().trim(),
            format!("saved profile.yaml fields: {field}")
        );
    }
    let saved = careerbrew_setup::value::from_canon(
        &careerbrew_vault::pyyaml_read::read(&profile(&plain)).unwrap(),
    );
    assert_eq!(saved["name"], "Synthetic Name");
    assert_eq!(saved["employer"], "Synthetic Employer");
    assert_eq!(saved["other"]["nested"], "kept");
}

#[test]
fn a_writer_waits_for_the_lock_and_keeps_the_other_change() {
    strict(NOW);
    let plain = home("412-lock", "name: a\nemployer: b\n");
    let path = plain.data.join(".profile-set.lock");
    let lock = careerbrew_vault::lock::acquire_exact(&path).unwrap();
    let args = ["data", "set", "profile.yaml", "--name", "Synthetic Name"];
    let mut writer = program(&plain, &args).spawn().unwrap();
    // Linux shows the open lock. Elsewhere the writer only gets time to reach it.
    #[cfg(target_os = "linux")]
    assert!(waiting_on_lock(&writer, &path));
    #[cfg(not(target_os = "linux"))]
    std::thread::sleep(std::time::Duration::from_millis(500));
    assert!(
        writer.try_wait().unwrap().is_none(),
        "the writer did not wait"
    );
    fs::write(
        plain.data.join("profile.yaml"),
        "name: a\nemployer: Synthetic Employer\n",
    )
    .unwrap();
    drop(lock);
    assert!(writer.wait().unwrap().success());
    assert_eq!(
        profile(&plain),
        "name: \"Synthetic Name\"\nemployer: Synthetic Employer\n"
    );
}
