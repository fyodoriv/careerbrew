//! Owner-approved MCP repair, with a fake launchd probe and GitHub CLI.
mod port_home;

use port_home::Home;
use serde_json::Value;
use std::fs;
use std::os::unix::fs::{symlink, PermissionsExt};
use std::path::Path;
use std::process::Command;

const NOW: &str = "2026-10-20T09:00:00+00:00";
const CONFIG: &str = r#"{"unrelated":{"keep":true},"mcpServers":{"fixture":{"type":"http","url":"https://api.githubcopilot.com/mcp","headers":{"Authorization":"Bearer ${GITHUB_TOKEN}","X-Test":"keep"}}}}"#;

fn executable(path: &Path, body: &str) {
    fs::write(path, format!("#!/bin/sh\n{body}\n")).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
}

#[test]
fn repair_is_confirmed_once_and_the_helper_follows_the_stable_gh_entry() {
    let home = Home::new(&[]);
    let dir = home.base.join("fake tools");
    fs::create_dir(&dir).unwrap();
    let probe = dir.join("launchctl");
    let gh = dir.join("gh");
    let first = dir.join("first");
    let second = dir.join("second");
    executable(
        &first,
        "test \"$*\" = 'auth token --hostname github.com' || exit 2\necho synthetic-first\ntouch \"$HOME/called\"",
    );
    symlink(&first, &gh).unwrap();
    let target = home.base.join("owner.json");
    let link = home.base.join("claude.json");
    fs::write(&target, CONFIG).unwrap();
    fs::set_permissions(&target, fs::Permissions::from_mode(0o640)).unwrap();
    symlink(&target, &link).unwrap();
    let path = format!("{}:/usr/bin:/bin", dir.display());
    let args = ["day", "start", "--fix", "--yes", "--json"];
    let env = [
        ("PATH", path.as_str()),
        ("CAREERBREW_CLAUDE_CONFIG", link.to_str().unwrap()),
    ];
    let snapshot = || {
        (
            fs::read(&target).unwrap(),
            fs::metadata(&target).unwrap().modified().unwrap(),
            fs::metadata(&target).unwrap().permissions().mode(),
            fs::read_link(&link).unwrap(),
        )
    };
    let before = snapshot();
    executable(&dir.join("git"), "touch \"$HOME/update-attempt\"\nexit 1");
    let (code, out, _) = home.run_with(NOW, &env, &["day", "start", "--fix"]);
    assert_eq!(code, 2, "{out}");
    assert!(out.contains("--yes"), "{out}");
    assert_eq!(snapshot(), before);
    let calls = home.base.join("probes");
    fs::write(&calls, "").unwrap();
    executable(&probe, "echo \"$*\" >> \"$HOME/probes\"\nexit 7");
    let (code, out, err) = home.run_with(
        NOW,
        &[
            env[0],
            env[1],
            ("CAREERBREW_NATIVE_REPO", home.base.to_str().unwrap()),
        ],
        &["day", "start", "--update-only", "--fix", "--yes"],
    );
    assert_eq!(code, 2, "{out}{err}");
    assert!(out.contains("separately"), "{out}");
    assert!(!home.base.join("update-attempt").exists());
    assert_eq!(fs::read_to_string(&calls).unwrap(), "");
    assert_eq!(snapshot(), before);

    // A repair alone reaches the same probe, also when it fails.
    for script in [
        "echo synthetic-probe-failure >&2; exit 7",
        "echo synthetic-present; exit 7",
    ] {
        executable(
            &probe,
            &format!("echo \"$*\" >> \"$HOME/probes\"\n{script}"),
        );
        let (code, out, err) = home.run_with(NOW, &env, &args);
        assert_eq!(code, 0, "{out}{err}");
        let reply: Value = serde_json::from_str(&out).unwrap();
        for canary in ["synthetic-probe-failure", "synthetic-present"] {
            assert!(!out.contains(canary) && !err.contains(canary));
        }
        assert_eq!(reply["changed"], 0);
        let calls = home.base.join("probes");
        assert_eq!(fs::read_to_string(&calls).unwrap(), "getenv GITHUB_TOKEN\n");
        fs::remove_file(calls).unwrap();
        assert_eq!(snapshot(), before);
    }
    executable(&probe, "test \"$*\" = 'getenv GITHUB_TOKEN'");
    let (code, out, err) = home.run_with(NOW, &env, &args);
    assert_eq!(code, 0, "{out}{err}");
    let reply: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(reply["changed"], 1);
    assert!(link.is_symlink());
    assert_eq!(
        fs::metadata(&target).unwrap().permissions().mode() & 0o777,
        0o640
    );
    let written = fs::read_to_string(&target).unwrap();
    let saved: Value = serde_json::from_str(&written).unwrap();
    assert_eq!(saved["unrelated"], serde_json::json!({"keep":true}));
    assert_eq!(fs::read_link(&link).unwrap(), target);
    assert_eq!(
        saved["mcpServers"]["fixture"]["headers"],
        serde_json::json!({"X-Test":"keep"})
    );
    assert!(!written.contains("synthetic-first") && !home.base.join("called").exists());
    let helper = saved["mcpServers"]["fixture"]["headersHelper"]
        .as_str()
        .unwrap();
    let run = || {
        Command::new("/bin/sh")
            .args(["-c", helper])
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", &home.base)
            .output()
            .unwrap()
    };
    let output = run();
    assert!(output.status.success() && output.stderr.is_empty());
    assert!(home.base.join("called").is_file());
    let header: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert!(
        careerbrew_day::sha256_hex(header["Authorization"].as_str().unwrap())
            == careerbrew_day::sha256_hex("Bearer synthetic-first")
    );

    executable(&second, "echo synthetic-second");
    fs::remove_file(&gh).unwrap();
    fs::remove_file(&first).unwrap();
    symlink(&second, &gh).unwrap();
    let output = run();
    assert!(output.status.success());
    let header: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert!(
        careerbrew_day::sha256_hex(header["Authorization"].as_str().unwrap())
            == careerbrew_day::sha256_hex("Bearer synthetic-second")
    );
    executable(
        &second,
        "echo synthetic-partial; echo synthetic-error >&2; exit 1",
    );
    let failure = run();
    assert!(!failure.status.success() && failure.stdout.is_empty() && failure.stderr.is_empty());
    let fixed = snapshot();
    let (code, out, err) = home.run_with(NOW, &env, &args);
    assert_eq!(code, 0, "{out}{err}");
    assert_eq!(serde_json::from_str::<Value>(&out).unwrap()["changed"], 0);
    assert_eq!(snapshot(), fixed);
}

#[test]
fn repair_keeps_an_edit_made_after_reading_the_config() {
    let home = Home::new(&[]);
    let config = home.base.join("repair.json");
    fs::write(&config, CONFIG).unwrap();
    let owner_edit = CONFIG.replace("\"keep\":true", "\"keep\":true,\"owner_edit\":true");
    fs::write(home.base.join("owner-edit"), &owner_edit).unwrap();
    let bin = &home.base;
    executable(
        &bin.join("launchctl"),
        "cat \"$HOME/owner-edit\" > \"$CAREERBREW_CLAUDE_CONFIG\"",
    );
    executable(&home.base.join("gh"), "exit 9");
    let path = format!("{}:/usr/bin:/bin", home.base.display());
    let (code, out, err) = home.run_with(
        NOW,
        &[
            ("PATH", &path),
            ("CAREERBREW_CLAUDE_CONFIG", config.to_str().unwrap()),
        ],
        &["day", "start", "--fix", "--yes", "--json"],
    );
    assert_eq!(code, 2, "{out}{err}");
    assert!(out.contains("changed during repair"), "{out}");
    assert_eq!(fs::read_to_string(&config).unwrap(), owner_edit);
    assert!(!fs::read_dir(&home.base).unwrap().any(|entry| {
        entry
            .unwrap()
            .file_name()
            .to_str()
            .is_some_and(|name| name.starts_with(".careerbrew-mcp-") && name.ends_with(".tmp"))
    }));
}

#[test]
fn stale_header_changes_only_after_a_successful_independent_probe() {
    // Intentional Python difference (#27): a nonempty value can be stale.
    let home = Home::new(&[]);
    let config = home.base.join("repair.json");
    fs::write(&config, CONFIG).unwrap();
    let bin = &home.base;
    let path = format!("{}:/usr/bin:/bin", bin.display());
    executable(&bin.join("launchctl"), "echo synthetic-old");
    for (script, changed) in [
        ("echo synthetic-new; exit 7", 0),
        ("echo synthetic-old", 0),
        (
            r#"test -z "${GH_TOKEN+x}${GITHUB_TOKEN+x}" || exit 9
echo synthetic-new"#,
            1,
        ),
        ("exit 9", 0),
    ] {
        executable(&home.base.join("gh"), script);
        let (code, out, err) = home.run_with(
            NOW,
            &[
                ("PATH", &path),
                ("GH_TOKEN", "synthetic-shadow"),
                ("GITHUB_TOKEN", "synthetic-shadow"),
                ("CAREERBREW_CLAUDE_CONFIG", config.to_str().unwrap()),
            ],
            &["day", "start", "--fix", "--yes", "--json"],
        );
        assert_eq!(code, 0);
        assert!(!out.contains("synthetic-") && err.is_empty());
        assert_eq!(
            serde_json::from_str::<Value>(&out).unwrap()["changed"],
            changed
        );
        assert!(!fs::read_to_string(&config).unwrap().contains("synthetic-"));
    }
    assert!(fs::read_to_string(config)
        .unwrap()
        .contains("headersHelper"));
}
