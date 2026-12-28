//! Exercise the day-start refresh against a local upstream, with repairs stubbed.
#![cfg(unix)]
use serde_json::Value;
use std::{
    fs,
    os::unix::fs::{symlink, PermissionsExt},
    path::Path,
    process::Command,
};

fn isolated(dir: &Path, program: &str) -> Command {
    let mut command = Command::new(program);
    command
        .env_clear()
        .current_dir(dir)
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", dir)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_ALLOW_PROTOCOL", "file");
    command
}

fn git(dir: &Path, args: &[&str]) -> String {
    let out = isolated(dir, "git")
        .args([
            "-c",
            "user.name=Example",
            "-c",
            "user.email=example@example.com",
        ])
        .args(args)
        .output()
        .unwrap();
    assert!(out.status.success(), "{args:?}: {out:?}");
    String::from_utf8(out.stdout).unwrap().trim().to_owned()
}

fn commit(repo: &Path, name: &str, text: &str) {
    fs::write(repo.join(name), text).unwrap();
    git(repo, &["add", "--", name]);
    git(repo, &["commit", "-q", "-m", "fixture"]);
}

fn update(root: &Path, checkout: &Path, moved: bool) -> Value {
    let bin = root.join("bin");
    let home = root.join("home");
    let records = root.join("records");
    for dir in [&bin, &home, &records] {
        fs::create_dir(dir).unwrap();
    }
    fs::write(records.join(".plaintext"), "").unwrap();
    fs::write(records.join("settings.yaml"), "timezone: Etc/UTC\n").unwrap();
    // The real git performs all operations. No installer or sync command runs.
    for tool in ["uv", "bash"] {
        symlink("/usr/bin/true", bin.join(tool)).unwrap();
    }
    // Only the temporary clone and its command folder may be queried.
    let git = bin.join("git");
    fs::write(
        &git,
        r#"#!/bin/sh
[ "$1" = -C ] || exit 90
case "$2" in
    "$CAREERBREW_NATIVE_REPO"|"$CAREERBREW_NATIVE_REPO/commands") ;;
    *) exit 91 ;;
esac
PATH=/usr/bin:/bin
export PATH
exec git "$@"
"#,
    )
    .unwrap();
    fs::set_permissions(git, fs::Permissions::from_mode(0o755)).unwrap();
    let launcher = bin.join("careerbrew");
    fs::write(
        &launcher,
        "#!/bin/sh\n# careerbrew launcher, written by scripts/install-launcher.sh\n",
    )
    .unwrap();
    fs::set_permissions(launcher, fs::Permissions::from_mode(0o755)).unwrap();
    let out = isolated(checkout, env!("CARGO_BIN_EXE_careerbrew-native"))
        .env("PATH", format!("{}:/usr/bin:/bin", bin.display()))
        .env("HOME", home)
        .env("CAREERBREW_BIN_DIR", bin)
        .env("CAREERBREW_NATIVE_REPO", checkout)
        .env(
            "CAREERBREW_HOME",
            careerbrew_vault::test_home::marked(records),
        )
        .env("CAREERBREW_NOW", "2026-11-20T09:00:00")
        .env("CAREERBREW_EVENTS", "off")
        .env("DO_NOT_TRACK", "1")
        .env("TZ", "UTC")
        .args(["day", "start", "--update-only", "--force", "--json"])
        .output()
        .unwrap();
    assert_eq!(
        out.status.code(),
        Some(if moved { 0 } else { 1 }),
        "{out:?}"
    );
    let report: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(report["ok"], moved, "{report}");
    assert_eq!(report["updated"], moved, "{report}");
    let rows = report["refresh"].as_array().unwrap();
    assert_eq!(rows.len(), 1);
    rows[0].clone()
}

#[test]
fn refresh_preserves_edits_and_counts_the_actual_upstream_commits() {
    const KEPT: &str = "fast-forwarded (local changes kept)";
    for (case, behind, status) in [
        ("overlap", 4, "local changes"),
        ("independent", 2, KEPT),
        ("staged", 1, KEPT),
        ("current", 0, "local changes"),
        ("diverged", 1, "local changes"),
        ("clean", 1, "fast-forwarded"),
    ] {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let upstream = root.join("upstream");
        let checkout = root.join("checkout");
        git(
            &root,
            &["init", "-q", "--template=", "-b", "main", "upstream"],
        );
        fs::create_dir(upstream.join("commands")).unwrap();
        commit(&upstream, "commands/careerbrew.md", "Synthetic command.\n");
        commit(&upstream, "README.md", "base\n");
        git(
            &root,
            &["clone", "-q", "--template=", "upstream", "checkout"],
        );
        let target = if case == "overlap" {
            "README.md"
        } else {
            "other.txt"
        };
        for n in 0..behind {
            commit(&upstream, target, &format!("upstream {n}\n"));
        }
        if case == "diverged" {
            commit(&checkout, "mine.txt", "local commit\n");
        }
        if case != "clean" {
            fs::write(checkout.join("README.md"), "my edit\n").unwrap();
        }
        if case == "staged" {
            git(&checkout, &["add", "README.md"]);
        }
        let head = |dir: &Path| git(dir, &["rev-parse", "HEAD"]);
        let before = head(&checkout);
        let moved = status != "local changes";
        let row = update(&root, &checkout, moved);
        let after = head(&checkout);
        assert_eq!(row["status"], status, "{case}");
        assert_eq!(row["behind"], behind, "{case}");
        assert_eq!(row["before"], &before[..12], "{case}");
        assert_eq!(row["after"], &after[..12], "{case}");
        assert_eq!(
            after,
            if moved { head(&upstream) } else { before },
            "{case}"
        );
        if case != "clean" {
            assert_eq!(
                fs::read_to_string(checkout.join("README.md")).unwrap(),
                "my edit\n",
                "{case}"
            );
        }
        if case == "staged" {
            assert_eq!(
                git(&checkout, &["diff", "--cached", "--name-only"]),
                "README.md"
            );
            assert_eq!(git(&checkout, &["show", ":README.md"]), "my edit");
        }
    }
}

#[test]
fn the_work_day_skill_keeps_lessons_off_a_pull_only_checkout() {
    let skill = include_str!("../../../skills/careerbrew-work-day/SKILL.md");
    for phrase in [
        "On a pull-only or corporate checkout",
        "Never append to `LESSONS.md` by hand",
        "careerbrew day handoff add lessons",
        "careerbrew peer export",
    ] {
        assert!(skill.contains(phrase), "{phrase}");
    }
    assert!(include_str!("../../../evals/cases/024-work-day.yaml")
        .contains("id: work-day-lesson-on-pull-only-checkout"));
}
