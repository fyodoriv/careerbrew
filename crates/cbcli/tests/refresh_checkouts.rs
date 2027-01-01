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

/// The stubbed tools and records of one day start.
fn fixture(root: &Path, settings: &str) {
    let bin = root.join("bin");
    let home = root.join("home");
    let records = root.join("records");
    for dir in [&bin, &home, &records] {
        fs::create_dir(dir).unwrap();
    }
    fs::write(records.join(".plaintext"), "").unwrap();
    let settings = format!("timezone: Etc/UTC\n{settings}");
    fs::write(records.join("settings.yaml"), settings).unwrap();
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
    "$CAREERBREW_NATIVE_REPO"|"$CAREERBREW_NATIVE_REPO/commands"|"$CAREERBREW_NATIVE_REPO/skills/careerbrew-work-day/parts") ;;
    "${CAREERBREW_NATIVE_REPO%/checkout}/extra") ;;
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
}

fn day_start(root: &Path, checkout: &Path, more: &[&str]) -> std::process::Output {
    start_command(root, checkout)
        .arg("--json")
        .args(more)
        .output()
        .unwrap()
}

/// Native command in the fixture's isolated checkout and data home.
fn native_command(root: &Path, checkout: &Path) -> Command {
    let bin = root.join("bin");
    let home = root.join("home");
    let records = root.join("records");
    let mut command = isolated(checkout, env!("CARGO_BIN_EXE_careerbrew-native"));
    command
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
        .env("TZ", "UTC");
    command
}

fn start_command(root: &Path, checkout: &Path) -> Command {
    let mut command = native_command(root, checkout);
    command.args(["day", "start", "--update-only"]);
    command
}

fn update(root: &Path, checkout: &Path, moved: bool) -> Value {
    assert!(!checkout.join("commands/careerbrew.md").exists());
    assert!(checkout
        .join("skills/careerbrew-work-day/parts/app.md")
        .is_file());
    fixture(root, "");
    let out = day_start(root, checkout, &["--force"]);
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
        fs::create_dir_all(upstream.join("skills/careerbrew-work-day/parts/")).unwrap();
        commit(
            &upstream,
            "skills/careerbrew-work-day/parts/app.md",
            "Synthetic command.\n",
        );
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

const RETURN: &str = "day_branch_return: true\n";

/// An upstream and its clone, both on `main`. `local.cfg` is ignored, and only
/// the second commit of `main` tracks it.
fn pair(root: &Path) -> std::path::PathBuf {
    let upstream = root.join("upstream");
    git(
        root,
        &["init", "-q", "--template=", "-b", "main", "upstream"],
    );
    fs::create_dir_all(upstream.join("skills/careerbrew-work-day/parts/")).unwrap();
    commit(
        &upstream,
        "skills/careerbrew-work-day/parts/app.md",
        "Synthetic command.\n",
    );
    commit(&upstream, ".gitignore", "local.cfg\n");
    fs::write(upstream.join("local.cfg"), "tracked\n").unwrap();
    git(&upstream, &["add", "-f", "--", "local.cfg"]);
    git(&upstream, &["commit", "-q", "-m", "fixture"]);
    git(
        root,
        &["clone", "-q", "--template=", "upstream", "checkout"],
    );
    root.join("checkout")
}

/// A clean and pushed branch with one command file that `main` does not have.
fn topic(checkout: &Path, from: &str) {
    git(checkout, &["checkout", "-q", "-b", "topic", from]);
    fs::create_dir_all(checkout.join("commands")).unwrap();
    commit(checkout, "commands/topic.md", "Synthetic topic.\n");
    git(checkout, &["push", "-q", "-u", "origin", "topic"]);
}

fn branch(checkout: &Path) -> String {
    git(checkout, &["symbolic-ref", "--short", "HEAD"])
}

fn report(out: &std::process::Output) -> Value {
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    serde_json::from_slice(&out.stdout).unwrap()
}

fn says_the_switch_changed_the_checkout(report: &Value) {
    assert_eq!(report["updated"], true, "{report}");
    let changed = report["changed_files"].as_array().unwrap();
    assert_eq!(changed.len(), 1, "{report}");
    let name = changed[0].as_str().unwrap();
    assert!(name.ends_with("commands/topic.md"), "{report}");
}

#[test]
fn a_branch_return_keeps_an_ignored_file_that_main_tracks() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let checkout = pair(&root);
    topic(&checkout, "HEAD~1");
    fs::write(checkout.join("local.cfg"), "mine\n").unwrap();
    fixture(&root, RETURN);
    let report = report(&day_start(&root, &checkout, &["--force"]));
    assert_eq!(
        fs::read_to_string(checkout.join("local.cfg")).unwrap(),
        "mine\n"
    );
    assert_eq!(branch(&checkout), "topic");
    let note = report["branches"].to_string();
    assert!(note.contains("kept: git refused the switch"), "{report}");
}

#[test]
fn a_branch_return_counts_as_an_update() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let checkout = pair(&root);
    fixture(&root, RETURN);
    // Leaves the recent success that the last start reuses.
    report(&day_start(&root, &checkout, &["--force"]));
    topic(&checkout, "HEAD");
    let full = report(&day_start(&root, &checkout, &["--force"]));
    assert_eq!(branch(&checkout), "main");
    says_the_switch_changed_the_checkout(&full);

    git(&checkout, &["checkout", "-q", "topic"]);
    let short = report(&day_start(&root, &checkout, &[]));
    assert_eq!(branch(&checkout), "main");
    assert!(short["skipped_minutes_ago"].is_number(), "{short}");
    says_the_switch_changed_the_checkout(&short);
}

#[test]
fn a_return_at_the_same_commit_still_reports_a_failed_stamp_removal() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let checkout = pair(&root);
    git(&checkout, &["checkout", "-q", "-b", "topic"]);
    git(&checkout, &["push", "-q", "-u", "origin", "topic"]);
    fixture(&root, RETURN);
    // A folder in place of the stamp file cannot be removed as a file.
    fs::create_dir_all(root.join("records/work/update-success.json")).unwrap();
    let out = day_start(&root, &checkout, &["--force"]);
    assert_eq!(branch(&checkout), "main");
    let said = format!("{out:?}");
    assert!(
        said.contains("could not remove work/update-success.json"),
        "{said}"
    );
}

#[test]
fn a_missing_plugin_digest_refuses_before_switch_and_reinstall_repairs_it() {
    let digest = format!(",\"tree_sha256\":\"{}\"", "0".repeat(64));
    for (digest, stays, flags) in [
        ("", "topic", &[][..]),
        ("", "topic", &["--force"][..]),
        (digest.as_str(), "main", &["--force"][..]),
    ] {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let checkout = pair(&root);
        topic(&checkout, "HEAD");
        fixture(&root, RETURN);
        let records = root.join("records");
        fs::create_dir_all(records.join("plugins/demo")).unwrap();
        let manifest = "name: demo\nversion: 1.0.0\n";
        fs::write(
            records.join("plugins/demo/careerbrew-plugin.yaml"),
            manifest,
        )
        .unwrap();
        let lock = format!(
            "{{\"plugins\":{{\"demo\":{{\"name\":\"demo\",\"version\":\"1.0.0\",\"origin\":\"plugin:demo\"{digest}}}}}}}"
        );
        let path = records.join("plugins.lock.json");
        fs::write(&path, &lock).unwrap();
        let out = start_command(&root, &checkout)
            .args(flags)
            .output()
            .unwrap();
        assert_eq!(branch(&checkout), stays, "{digest}");
        if !digest.is_empty() {
            // The synthetic plugin has no source to refresh after the switch.
            assert!(matches!(out.status.code(), Some(0 | 1)), "{out:?}");
            continue;
        }
        assert_eq!(out.status.code(), Some(64), "{out:?}");
        assert_eq!(String::from_utf8(out.stderr).unwrap(), concat!(
            "refused: this input is not supported.\n",
            "refused: - A plugin entry in plugins.lock.json has no tree digest, so reinstall that plugin with careerbrew plugin add <trusted-source-folder>.\n",
            "native: unsupported day.start\n"
        ));
        assert_eq!(fs::read_to_string(&path).unwrap(), lock);

        let source = root.join("trusted-source-folder");
        fs::create_dir(&source).unwrap();
        fs::write(source.join("careerbrew-plugin.yaml"), manifest).unwrap();
        let add = native_command(&root, &checkout)
            .args(["plugin", "add"])
            .arg(source)
            .output()
            .unwrap();
        assert!(add.status.success(), "{add:?}");
        let repaired: Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
        let hash = repaired["plugins"]["demo"]["tree_sha256"].as_str().unwrap();
        assert_eq!(hash.len(), 64);
        assert!(hash.bytes().all(|b| b.is_ascii_hexdigit()));
    }
}

/// Three missing programs: one install works, one fails, one is too slow.
/// Each command writes its name to `ran.log` first. The failed one names the
/// `extra` checkout and prints a planted secret on both streams; the command
/// text does not hold the secret as one word.
fn install_settings(root: &Path) -> String {
    let (log, bin) = (root.join("ran.log"), root.join("bin"));
    let (log, bin) = (log.display(), bin.display());
    let extra = root.join("extra");
    let extra = extra.display();
    format!(
        r#"work_gate_seconds: 1
day_recommended_items:
  - "tool-fails=echo tool-fails >> '{log}'; : '{extra}'; printf 'synthetic-%s\\n' secret-out; printf 'synthetic-%s\\n' secret-err >&2; exit 3"
  - "tool-slow=echo tool-slow >> '{log}'; sleep 30"
  - "tool-works=echo tool-works >> '{log}'; cp /usr/bin/true '{bin}/tool-works'"
"#
    )
}

fn ran(root: &Path) -> String {
    fs::read_to_string(root.join("ran.log")).unwrap_or_default()
}

#[test]
fn recommended_items_are_only_named_while_the_install_setting_is_off() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let checkout = pair(&root);
    fixture(&root, &install_settings(&root));
    let report = report(&day_start(&root, &checkout, &["--force"]));
    assert_eq!(ran(&root), "");
    assert_eq!(report["recommended_missing"].as_array().unwrap().len(), 3);
    assert!(report["recommended_installs"].is_null(), "{report}");
}

#[test]
fn a_failed_or_slow_install_does_not_stop_the_start_and_runs_once_a_day() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let checkout = pair(&root);
    git(&root, &["clone", "-q", "--template=", "upstream", "extra"]);
    let extra = root.join("extra").display().to_string();
    let settings = format!(
        "work_checkouts:\n  - '{extra}'\nday_install_recommended: true\n{}",
        install_settings(&root)
    );
    fixture(&root, &settings);

    let out = day_start(&root, &checkout, &["--force"]);
    let first = report(&out);
    assert_eq!(first["ok"], true, "{first}");
    assert_eq!(ran(&root), "tool-fails\ntool-slow\ntool-works\n");
    let results: Vec<&str> = first["recommended_installs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["result"].as_str().unwrap())
        .collect();
    assert_eq!(
        results,
        [
            "failed (exit 3)",
            "failed (stopped at the time limit of 1 s)",
            "installed",
        ]
    );
    assert_eq!(first["recommended_missing"].as_array().unwrap().len(), 2);
    // The command shows before its result.
    let said = String::from_utf8_lossy(&out.stderr);
    let command = said.find("installing tool-fails: echo tool-fails").unwrap();
    let result = said.find("tool-fails: failed (exit 3").unwrap();
    assert!(command < result, "{said}");
    let answer = String::from_utf8_lossy(&out.stdout);
    for text in [&answer, &said] {
        assert!(!text.contains("synthetic-secret"), "{text}");
        assert!(!text.contains(&extra), "{text}");
    }

    let again = report(&day_start(&root, &checkout, &["--force"]));
    assert_eq!(ran(&root), "tool-fails\ntool-slow\ntool-works\n");
    assert!(again["recommended_installs"].is_null(), "{again}");
    assert_eq!(again["recommended_missing"].as_array().unwrap().len(), 2);

    // A record of another day does not hold the installs back.
    let record = root.join("records/work/install-tried.json");
    let text = fs::read_to_string(&record).unwrap();
    fs::write(&record, text.replace("2026-11-20", "2026-11-19")).unwrap();
    report(&day_start(&root, &checkout, &["--force"]));
    assert_eq!(
        ran(&root),
        "tool-fails\ntool-slow\ntool-works\ntool-fails\ntool-slow\n"
    );

    // The plain text hides the same parts.
    fs::remove_file(&record).unwrap();
    let out = start_command(&root, &checkout)
        .arg("--force")
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains("install of tool-fails ran: "), "{text}");
    assert!(!text.contains("synthetic-secret"), "{text}");
    assert!(!text.contains(&extra), "{text}");
}

/// The first installer brings the second program too.
#[test]
fn a_program_that_an_earlier_install_brought_is_not_installed_again() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let checkout = pair(&root);
    let (log, bin) = (root.join("ran.log"), root.join("bin"));
    let (log, bin) = (log.display(), bin.display());
    let settings = format!(
        r#"day_install_recommended: true
day_recommended_items:
  - "tool-first=exit 1"
  - "tool-both=cp /usr/bin/true '{bin}/tool-first'; echo tool-both >> '{log}'; cp /usr/bin/true '{bin}/tool-both'; cp /usr/bin/true '{bin}/tool-second'"
  - "tool-second=echo tool-second >> '{log}'"
"#
    );
    fixture(&root, &settings);

    let report = report(&day_start(&root, &checkout, &["--force"]));
    assert_eq!(ran(&root), "tool-both\n");
    assert_eq!(report["recommended_installs"].as_array().unwrap().len(), 2);
    assert!(report["recommended_missing"].is_null(), "{report}");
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

/// Review leftover (#3053): a line added by hand leaves the checkout dirty.
#[test]
fn the_companion_and_push_skills_save_lessons_by_command() {
    for (name, skill) in [
        (
            "work-companion",
            include_str!("../../../skills/careerbrew-work-companion/SKILL.md"),
        ),
        (
            "project-push",
            include_str!("../../../skills/careerbrew-project-push/SKILL.md"),
        ),
    ] {
        let command = format!("careerbrew day handoff add lessons \"<line>\" --skill {name}`");
        assert!(skill.contains(&command), "{name}");
        assert!(!skill.contains("Append one dated line"), "{name}");
    }
}
