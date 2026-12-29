//! What an install does when the Python files leave (#3062): synthetic homes,
//! no Python runs. The fourth point, an old `.venv`, is in `ready_program.rs`.
mod port_home;
use port_home::Home;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

const NOW: &str = "2026-12-28T10:00:00";

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

// Intentional difference from Python. A stale checkout must not turn
// a correct solution into a failed attempt. This runs outside oracle replay.
#[test]
fn replay_grades_with_the_path_runner_when_the_checkout_lacks_pytest() {
    use std::os::unix::fs::{symlink, PermissionsExt};
    let home = Home::new(&[]);
    let repo = home.base.join("sample");
    let checkout = home.base.join("current");
    let bin = home.base.join("tools");
    for path in [repo.join("tests"), checkout.join(".venv/bin"), bin.clone()] {
        std::fs::create_dir_all(path).unwrap();
    }
    let git = |args: &[&str]| {
        let out = Command::new("/usr/bin/git")
            .env_clear()
            .env("HOME", &home.base)
            .env("PATH", "/usr/bin:/bin")
            .current_dir(&repo)
            .args([
                "-c",
                "user.name=Fixture",
                "-c",
                "user.email=test@example.invalid",
            ])
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
    };
    git(&["init", "-q"]);
    git(&["commit", "--allow-empty", "-qm", "start"]);
    std::fs::write(repo.join("tests/test_add.py"), "").unwrap();
    git(&["add", "tests/test_add.py"]);
    git(&["commit", "-qm", "exercise (#7)"]);
    symlink("/usr/bin/false", checkout.join(".venv/bin/python")).unwrap();
    symlink("/usr/bin/git", bin.join("git")).unwrap();
    let runner = bin.join("python3");
    std::fs::write(
        &runner,
        r#"#!/bin/sh
[ "$*" = "-m pytest --version" ] && exit 0
[ "$3" = -q ] && [ -f tests/test_add.py ] && [ -f solution.txt ]
"#,
    )
    .unwrap();
    std::fs::set_permissions(&runner, std::fs::Permissions::from_mode(0o755)).unwrap();
    let run = |args: &[&str]| {
        let out = home
            .command(NOW, &[], args)
            .env("CAREERBREW_NATIVE_REPO", &checkout)
            .env("PATH", &bin)
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
    };
    run(&[
        "learn",
        "replay",
        "start",
        "alpha",
        "7",
        "--repo",
        repo.to_str().unwrap(),
    ]);
    let replay = home.data.join("learn/alpha/replay");
    std::fs::write(replay.join("7/solution.txt"), "correct").unwrap();
    run(&["learn", "replay", "check", "alpha", "7"]);
    let attempt: serde_json::Value =
        serde_json::from_slice(&std::fs::read(replay.with_extension("jsonl")).unwrap()).unwrap();
    assert_eq!(attempt["passed"], true);
}

#[test]
fn a_launcher_on_a_checkout_without_python_runs_the_program_or_names_one_step() {
    for mode in [None, Some("--python")] {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path().canonicalize().unwrap();
        let (checkout, bin, fake) = (
            base.join("O'Brien apps"),
            base.join("bin"),
            base.join("fake"),
        );
        std::fs::create_dir_all(checkout.join("target/release")).unwrap();
        std::fs::create_dir_all(&fake).unwrap();
        // The removal keeps the Rust workspace and drops `pyproject.toml`.
        std::fs::write(checkout.join("Cargo.toml"), "[workspace]\n").unwrap();
        // A `uv` that only repeats its words, so a Python start is visible.
        std::os::unix::fs::symlink("/bin/echo", fake.join("uv")).unwrap();
        let path = format!("{}:/usr/bin:/bin", fake.display());
        let command = |program: &Path| {
            let mut command = Command::new(program);
            command
                .env_clear()
                .env("PATH", &path)
                .env("HOME", &base)
                .env("CAREERBREW_BIN_DIR", &bin)
                .env("CAREERBREW_EVENTS", "off");
            command
        };
        let installed = command(Path::new("/bin/bash"))
            .arg(repo().join("scripts/install-launcher.sh"))
            .args(mode)
            .arg(&checkout)
            .output()
            .unwrap();
        if mode.is_some() {
            assert_eq!(installed.status.code(), Some(64));
            assert!(!bin.join("careerbrew").exists());
            continue;
        }
        assert!(installed.status.success(), "{installed:?}");
        let run = || {
            command(Path::new("/bin/sh"))
                .arg(bin.join("careerbrew"))
                .arg("status")
                .output()
                .unwrap()
        };

        let missing = run();
        assert_eq!(missing.status.code(), Some(1), "{mode:?} {missing:?}");
        assert!(
            missing.stdout.is_empty(),
            "uv started: {mode:?} {missing:?}"
        );
        assert_eq!(
            String::from_utf8_lossy(&missing.stderr),
            "careerbrew-native is missing or not executable. Run scripts/native-program.sh in the checkout and retry.\n",
        );

        std::os::unix::fs::symlink(
            "/bin/echo",
            checkout.join("target/release/careerbrew-native"),
        )
        .unwrap();
        let present = run();
        assert!(present.status.success(), "{mode:?} {present:?}");
        assert_eq!(String::from_utf8_lossy(&present.stdout), "status\n");
    }
}

#[test]
fn the_list_and_the_checkup_name_each_plugin_file_that_uses_the_python_form() {
    let home = Home::new(&[("settings.yaml", "timezone: Etc/UTC\n")]);
    let plugin = home.base.join("demo-source");
    std::fs::create_dir_all(plugin.join("commands")).unwrap();
    for (name, text) in [
        (
            "careerbrew-plugin.yaml",
            "name: demo\nversion: 1.0.0\nrequires: '>=0.1.0'\ndescription: Synthetic plugin.\n\
             sources: [{kind: command, run: 'python3 collect.py'}]\n\
             checkup: [{name: history, run: [python3, -m, careerbrew.checkup_runs, last, demo, .]}]\n",
        ),
        ("collect.py", "if __name__ == \"__main__\": import careerbrew.paths\n"),
        (
            "commands/draft.md",
            "Then run:\n\npython3 -m careerbrew.work.drafts save\n",
        ),
        ("commands/watch.py", "import careerbrew.day.watch\n"),
        ("commands/stop.py", "from careerbrew.day.watch import stop\nstop()\n"),
        ("commands/stop_many.py", "from careerbrew.day.watch import (\n    status,  # local\n    stop,\n)\nstop()\n"),
        ("commands/list.py", "import os, careerbrew\n"),
        ("commands/inline.md", "python -c \"if True: import careerbrew\"\n"),
        ("commands/quoted.md", "python -c \"if '#': import careerbrew\"\n"),
        // The command itself, and another package, are not the Python form.
        (
            "commands/fine.md",
            "import os # unrelated, careerbrew\ncareerbrew plugin list\nimport careerbrewing\npython3 -m careerbrewing\npython -c \"import careerbrewing\"\n",
        ),
    ] {
        std::fs::write(plugin.join(name), text).unwrap();
    }
    home.ok(NOW, &["plugin", "add", plugin.to_str().unwrap()]);

    let listed = home.ok(NOW, &["plugin", "list"]);
    let env = [("CAREERBREW_PYTHON_INVENTORY", "1")];
    let (_, checked, _) = home.run_with(NOW, &env, &["plugin", "list"]);
    assert_eq!(checked, format!("python inventory v1\n{listed}"));
    let found: Vec<&str> = listed
        .lines()
        .filter(|line| line.starts_with("python form:"))
        .collect();
    assert_eq!(
        found,
        [
            "python form: demo/careerbrew-plugin.yaml -> use `careerbrew checkup-runs`",
            "python form: demo/collect.py -> use `the careerbrew command (docs/plugins.md)`",
            "python form: demo/commands/draft.md -> use `careerbrew draft`",
            "python form: demo/commands/inline.md -> use `the careerbrew command (docs/plugins.md)`",
            "python form: demo/commands/list.py -> use `the careerbrew command (docs/plugins.md)`",
            "python form: demo/commands/quoted.md -> use `the careerbrew command (docs/plugins.md)`",
            "python form: demo/commands/stop.py -> use `careerbrew day watch off`",
            "python form: demo/commands/stop_many.py -> use `careerbrew day watch off`",
            "python form: demo/commands/watch.py -> use `careerbrew day watch on`",
        ],
        "{listed}"
    );

    let (code, out, err) = home.run(NOW, &["checkup"]);
    assert!(code == 0 || code == 1, "exit {code}: {out}{err}");
    let report = home.read("out/reports/latest.json");
    assert!(
        report.contains("9 plugin file(s) use the Python form"),
        "{report}"
    );
    assert!(report.contains("demo/commands/draft.md"), "{report}");
}

/// The process that holds the watcher's two locks, as a live watcher does,
/// and the native loop that may replace it. Both end with the test.
struct Watcher(Child, PathBuf);

impl Watcher {
    /// `name` is its first command word: only a Python one is replaced. The
    /// shell never starts a file with that name.
    fn start(home: &Home, name: &str) -> Self {
        Self::start_with(home, name, "trap 'exit 0' TERM")
    }

    /// `on_term` is what it does when asked to stop.
    fn start_with(home: &Home, name: &str, on_term: &str) -> Self {
        let day = home.data.join("day");
        std::fs::create_dir_all(&day).unwrap();
        let held = |file: &str| {
            let lock = std::fs::File::create(day.join(file)).unwrap();
            lock.lock().unwrap();
            lock
        };
        let (watch, turn) = (held("watch.lock"), held("watch.loop.lock"));
        // The child shares both locks and keeps them until it ends.
        let child = Command::new("/bin/sh")
            .arg0(name)
            .args([
                "-c",
                &format!(
                    "{on_term}; trap '' USR1; while :; do sleep 1 </dev/null >/dev/null 2>&1; done"
                ),
                "-m",
                "careerbrew.day.watch",
            ])
            .stdin(Stdio::from(watch))
            .stdout(Stdio::from(turn))
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let pid = child.id();
        std::fs::write(day.join("watch.loop.lock"), pid.to_string()).unwrap();
        home.write(
            "day/watch.json",
            &format!("{{\"state\": \"on\", \"pid\": {pid}}}"),
        );
        Watcher(child, day.join("watch.loop.lock"))
    }
}

impl Drop for Watcher {
    fn drop(&mut self) {
        let loop_pid = std::fs::read_to_string(&self.1)
            .ok()
            .and_then(|text| text.trim().parse::<u32>().ok());
        if let Some(pid) = loop_pid.filter(|pid| *pid != self.0.id() && *pid > 1) {
            let _ = Command::new("/bin/kill").arg(pid.to_string()).status();
        }
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
fn watch_on_replaces_a_python_watcher_and_keeps_any_other() {
    for (name, replaced) in [("stand-in-python", true), ("stand-in", false)] {
        let home = Home::new(&[("settings.yaml", "timezone: Etc/UTC\n")]);
        let mut watcher = Watcher::start(&home, name);
        let said = home.ok(NOW, &["day", "watch", "on"]);
        assert_eq!(
            said.contains("already running"),
            !replaced,
            "{name}: {said}"
        );
        assert_eq!(watcher.0.try_wait().unwrap().is_some(), replaced, "{name}");
        // A replacement is a new process that holds the loop lock.
        let mut holder = None;
        careerbrew_workexec::watch::signal_loop(&home.data, |pid| holder = Some(i64::from(pid)));
        let holder = holder.expect("no process holds the loop lock");
        assert_eq!(holder != i64::from(watcher.0.id()), replaced, "{name}");
    }
}

#[test]
fn start_does_not_call_the_watcher_on_while_a_python_one_still_runs() {
    let home = Home::new(&[("settings.yaml", "timezone: Etc/UTC\n")]);
    // This one ignores the request to stop.
    let _watcher = Watcher::start_with(&home, "stand-in-python", "trap '' TERM");
    let (_, out, err) = home.run(NOW, &["start", "--no-web", "--no-refresh"]);
    let report = home.read("out/reports/latest.json");
    let report: serde_json::Value = serde_json::from_str(&report).unwrap();
    let has = |list: &str| {
        report[list]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["id"] == "watch")
    };
    assert!(has("blockers"), "{out}{err}{report}");
    assert!(!has("done"), "{report}");
    assert!(out.contains("1 blocker(s)"), "{out}{err}");
}
