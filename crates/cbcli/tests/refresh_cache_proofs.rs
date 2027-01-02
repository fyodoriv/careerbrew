//! `day start --update-only` reuses a recent successful refresh. Proves the
//! asserts of tests/unit/test_issue_477.py on the native binary, with a real
//! git against a local bare remote and fake `uv` and `bash`.
#![cfg(unix)]
use serde_json::Value;
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

const START: &str = "2026-11-20T09:00:00+00:00";
/// The one call a reused refresh makes: are the web pages still whole?
const PAGES_CHECK: &str = "bash scripts/build-web.sh --check";

fn built_in_parts() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../skills/careerbrew-work-day/parts")
        .canonicalize()
        .unwrap()
}

struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
    checkout: PathBuf,
}

/// An executable another process writes, so no test holds its write handle.
fn tool(root: &Path, name: &str, body: &str) {
    let text = root.join("tool.txt");
    fs::write(&text, format!("#!/bin/sh\n{body}\n")).unwrap();
    let done = Command::new("/usr/bin/install")
        .args(["-m", "755"])
        .args([&text, &root.join("bin").join(name)])
        .status()
        .unwrap();
    assert!(done.success());
}

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("/usr/bin/git")
        .env_clear()
        .current_dir(dir)
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", dir)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .args(["-c", "user.name=Synthetic"])
        .args(["-c", "user.email=synthetic@example.com"])
        .args(args)
        .output()
        .unwrap();
    assert!(out.status.success(), "{args:?}: {out:?}");
    String::from_utf8(out.stdout).unwrap().trim().to_owned()
}

impl Fixture {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        for folder in ["bin", "home", "records"] {
            fs::create_dir(root.join(folder)).unwrap();
        }
        fs::write(root.join("records/.plaintext"), "").unwrap();
        fs::write(root.join("records/settings.yaml"), "timezone: Etc/UTC\n").unwrap();
        tool(&root, "uv", "echo uv >>\"$FIXTURE/calls\"; exit 97");
        tool(
            &root,
            "bash",
            r#"echo "bash $*" >>"$FIXTURE/calls"
[ "$1" != scripts/install-launcher.sh ] || [ ! -f "$FIXTURE/fail" ]"#,
        );
        tool(
            &root,
            "git",
            "echo \"$*\" >>\"$FIXTURE/git-calls\"\n[ \"$3\" != fetch ] || echo fetch >>\"$FIXTURE/calls\"\nexec /usr/bin/git \"$@\"",
        );
        tool(
            &root,
            "careerbrew",
            "# careerbrew launcher, written by scripts/install-launcher.sh",
        );
        git(
            &root,
            &[
                "init",
                "-q",
                "--bare",
                "--template=",
                "-b",
                "main",
                "source.git",
            ],
        );
        git(
            &root,
            &["clone", "-q", "--template=", "source.git", "source"],
        );
        let checkout = root.join("source");
        git(&checkout, &["checkout", "-q", "-b", "main"]);
        for (name, text) in [
            ("README.md", "synthetic\n"),
            ("pyproject.toml", "# never read: uv is a fake\n"),
            (
                "skills/careerbrew-work-day/parts/app.md",
                "Synthetic command.\n",
            ),
            ("scripts/build-web.sh", "# never run: bash is a fake\n"),
        ] {
            let path = checkout.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        git(&checkout, &["add", "."]);
        git(&checkout, &["commit", "-q", "-m", "first"]);
        git(&checkout, &["push", "-q", "-u", "origin", "main"]);
        Self {
            _dir: dir,
            root,
            checkout,
        }
    }

    fn start(&self, now: &str, extra: &[&str]) -> Output {
        self.start_at(now, extra, &[])
    }

    fn start_at(&self, now: &str, extra: &[&str], env: &[(&str, &str)]) -> Output {
        let mut args = vec!["day", "start", "--update-only"];
        args.extend_from_slice(extra);
        self.run_at(now, &args, env)
    }

    fn run_at(&self, now: &str, args: &[&str], env: &[(&str, &str)]) -> Output {
        let bin = self.root.join("bin");
        let native = env!("CARGO_BIN_EXE_careerbrew-native");
        let mut cmd = Command::new(native);
        #[cfg(target_os = "linux")]
        if args == ["day", "run", "--json"] {
            cmd = Command::new("/usr/bin/strace");
            cmd.args([
                "-f",
                "-qq",
                "-s",
                "4096",
                "-e",
                "trace=execve,execveat,socket,connect,sendto,sendmsg",
                "-o",
            ])
            .arg(self.root.join("plan.trace"))
            .arg(native);
        }
        cmd.env_clear()
            .current_dir(&self.checkout)
            .env("PATH", format!("{}:/usr/bin:/bin", bin.display()))
            .env("HOME", self.root.join("home"))
            .env("FIXTURE", &self.root)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("CAREERBREW_BIN_DIR", &bin)
            .env(
                "CAREERBREW_HOME",
                careerbrew_vault::test_home::marked(self.root.join("records")),
            )
            .env("CAREERBREW_KEY_FILE", self.root.join("backup.key"))
            .env("CAREERBREW_NATIVE_REPO", &self.checkout)
            .env("CAREERBREW_NOW", now)
            .env("CAREERBREW_EVENTS", "off")
            .env("DO_NOT_TRACK", "1")
            .env("TZ", "UTC")
            .envs(env.iter().copied())
            .args(args)
            .output()
            .unwrap()
    }

    /// The JSON report; the exit code says the same as its `ok`.
    fn report(&self, now: &str, force: bool) -> Value {
        let extra: &[&str] = if force {
            &["--json", "--force"]
        } else {
            &["--json"]
        };
        let out = self.start(now, extra);
        let report: Value =
            serde_json::from_slice(&out.stdout).unwrap_or_else(|_| panic!("{out:?}"));
        let code = if report["ok"] == true { 0 } else { 1 };
        assert_eq!(out.status.code(), Some(code), "{out:?}");
        report
    }

    /// The fetches and repairs since the last call, in order.
    fn calls(&self) -> Vec<String> {
        let log = self.root.join("calls");
        let text = fs::read_to_string(&log).unwrap_or_default();
        let _ = fs::remove_file(log);
        text.lines().map(str::to_owned).collect()
    }
}

/// Plugin refresh runs in the native binary. Check it in the repair report.
fn work(calls: &[String]) -> Vec<&str> {
    calls
        .iter()
        .map(String::as_str)
        .filter(|call| !call.contains("build-web.sh"))
        .collect()
}

fn assert_full(f: &Fixture, report: &Value) {
    assert_eq!(
        work(&f.calls()),
        ["fetch", "bash scripts/install-launcher.sh"]
    );
    assert_eq!(
        report["repairs"],
        serde_json::json!([
            {"check":"web pages","ok":true},
            {"check":"launcher","ok":true},
            {"check":"plugins","ok":true}
        ])
    );
}

fn fetches(calls: &[String]) -> usize {
    calls.iter().filter(|call| *call == "fetch").count()
}

#[test]
// Intentional difference from Python: update-only uses the day plan's team gate.
fn update_only_advances_the_selected_teams_checkout() {
    let f = Fixture::new();
    let home = f.root.join("home");
    git(
        &home,
        &["clone", "-q", "--template=", "../source.git", "code/review"],
    );
    let review = home.join("code/review");
    git(
        &f.checkout,
        &["commit", "--allow-empty", "-qm", "upstream change"],
    );
    git(&f.checkout, &["push", "-q"]);
    let head = |dir: &Path| git(dir, &["rev-parse", "HEAD"]);
    let expected = head(&f.checkout);
    assert_ne!(head(&review), expected);
    fs::write(
        f.root.join("records/settings.yaml"),
        "timezone: Etc/UTC\nselected_team: team-a\nwork_steps:\n- {step: /review, teams: [team-a], uses: ['checkout:~/code/review']}\n",
    ).unwrap();
    let report = f.report(START, true);
    assert_eq!(head(&review), expected, "{report}");
}

#[test]
fn recent_success_skips_fetch_and_repairs() {
    let f = Fixture::new();
    let report = f.report(START, false);
    assert_eq!(report["ok"], true);
    assert_full(&f, &report);
    assert_eq!(f.report(START, false)["ok"], true);
    assert_eq!(f.calls(), [PAGES_CHECK]);
}

#[test]
fn skips_do_not_extend_the_window() {
    let f = Fixture::new();
    assert_eq!(f.report(START, false)["ok"], true);
    f.calls();
    let stamp = f.root.join("records/work/update-success.json");
    let saved = fs::read(&stamp).unwrap();
    let report = f.report("2026-11-20T09:29:59+00:00", false);
    assert_eq!(report["skipped_minutes_ago"], 29, "{report}");
    assert_eq!(f.calls(), [PAGES_CHECK]);
    assert_eq!(fs::read(&stamp).unwrap(), saved);
    let report = f.report("2026-11-20T09:30:00+00:00", false);
    assert_eq!(report["ok"], true, "{report}");
    assert!(report.get("skipped_minutes_ago").is_none(), "{report}");
    assert_full(&f, &report);
}

#[test]
fn force_failure_invalidates_previous_success() {
    let f = Fixture::new();
    assert_eq!(f.report(START, false)["ok"], true);
    f.calls();
    fs::write(f.root.join("fail"), "").unwrap();
    for force in [true, false] {
        let report = f.report(START, force);
        assert_eq!(report["ok"], false);
        let last = report["repairs"].as_array().unwrap().last().unwrap();
        assert_eq!(last["check"], "launcher");
        assert_eq!(last["ok"], false);
    }
    assert_eq!(fetches(&f.calls()), 2);
}

#[test]
fn local_changes_and_new_heads_force_refresh() {
    let f = Fixture::new();
    assert_eq!(f.report(START, false)["ok"], true);
    f.calls();
    fs::write(f.checkout.join("README.md"), "edited\n").unwrap();
    assert_eq!(f.report(START, false)["ok"], false);
    git(&f.checkout, &["commit", "-q", "-am", "local change"]);
    git(&f.checkout, &["push", "-q"]);
    let report = f.report(START, false);
    assert_eq!(report["ok"], true, "{report}");
    assert!(report.get("skipped_minutes_ago").is_none(), "{report}");
    git(
        &f.checkout,
        &["commit", "-q", "--allow-empty", "-m", "another change"],
    );
    git(&f.checkout, &["push", "-q"]);
    let report = f.report(START, false);
    assert_eq!(report["ok"], true, "{report}");
    assert!(report.get("skipped_minutes_ago").is_none(), "{report}");
    assert_eq!(fetches(&f.calls()), 3);
}

#[test]
fn a_later_update_discovers_a_new_checkout_with_the_same_remote() {
    let f = Fixture::new();
    let settings = format!(
        "timezone: Etc/UTC\nwork_checkouts: [careerbrew, '{}']\n",
        f.root.join("other").display()
    );
    fs::write(f.root.join("records/settings.yaml"), settings).unwrap();
    let other = f.root.join("other");
    fs::create_dir(&other).unwrap();
    fs::write(other.join(".git"), "gitdir: missing\n").unwrap();
    let before = f.report(START, false);
    assert_eq!(before["refresh"].as_array().unwrap().len(), 1, "{before}");
    assert_eq!(fetches(&f.calls()), 1);

    fs::remove_file(other.join(".git")).unwrap();
    git(
        &f.root,
        &["clone", "-q", "--template=", "source.git", "other"],
    );
    let after = f.report(START, false);
    assert_eq!(after["ok"], true, "{after}");
    let refreshed = after["refresh"].as_array().unwrap();
    assert_eq!(refreshed.len(), 2, "{after}");
    assert_eq!(refreshed[1]["for"], serde_json::json!(["setting"]));
    assert_eq!(refreshed[1]["status"], "current");
    assert_eq!(fetches(&f.calls()), 2, "refresh each checkout of a remote");

    // Update-only omits duplicate_of from its report. Plain start emits it.
    let parts = built_in_parts();
    let out = f.run_at(
        START,
        &["day", "start", "--json"],
        &[
            ("SHELL", "/bin/sh"),
            ("CAREERBREW_COMMANDS_DIR", parts.to_str().unwrap()),
        ],
    );
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    let start: Value = serde_json::from_slice(&out.stdout).unwrap();
    let rows = start["refresh"].as_array().unwrap();
    assert_eq!(rows.len(), 2, "{start}");
    assert_eq!(rows[0]["path"], f.checkout.to_str().unwrap());
    assert_eq!(rows[0]["duplicate_of"], "");
    assert_eq!(rows[1]["duplicate_of"], rows[0]["path"]);
}

#[test]
fn update_discovery_respects_git_worktrees_aliases_and_ceiling() {
    let f = Fixture::new();
    let linked = f.root.join("linked");
    git(
        &f.checkout,
        &[
            "worktree",
            "add",
            "-q",
            "--detach",
            linked.to_str().unwrap(),
        ],
    );
    assert!(linked.join(".git").is_file());
    let nested = linked.join("ceiling/leaf");
    fs::create_dir_all(&nested).unwrap();
    let command = nested.join("command.md");
    fs::write(&command, "# Synthetic command\n").unwrap();
    let alias = f.root.join("alias.md");
    std::os::unix::fs::symlink(&command, &alias).unwrap();
    let settings = format!(
        "timezone: Etc/UTC\nwork_checkouts: [careerbrew, '{}']\n",
        alias.display()
    );
    fs::write(f.root.join("records/settings.yaml"), &settings).unwrap();
    let report = |env: &[(&str, &str)], status| {
        let out = f.start_at(START, &["--json", "--force"], env);
        assert_eq!(out.status.code(), Some(status), "{out:?}");
        serde_json::from_slice::<Value>(&out.stdout).unwrap()
    };
    let with = report(&[], 1);
    let rows = with["refresh"].as_array().unwrap();
    assert_eq!(rows.len(), 2, "{with}");
    assert_eq!(rows[1]["status"], "detached");
    // The report hides checkout paths. Check the root Git actually received.
    let checked_linked_root = || {
        let log = f.root.join("git-calls");
        let calls = fs::read_to_string(&log).unwrap();
        let expected = format!("-C {} symbolic-ref --quiet --short HEAD", linked.display());
        assert!(calls.lines().any(|line| line == expected), "{calls}");
        fs::remove_file(log).unwrap();
    };
    checked_linked_root();
    let direct = settings.replace(alias.to_str().unwrap(), nested.to_str().unwrap());
    fs::write(f.root.join("records/settings.yaml"), direct).unwrap();
    assert_eq!(report(&[], 1)["refresh"][1]["status"], "detached");
    checked_linked_root();
    fs::write(f.root.join("records/settings.yaml"), settings).unwrap();
    let ceiling = linked.join("ceiling");
    let without = report(&[("GIT_CEILING_DIRECTORIES", ceiling.to_str().unwrap())], 0);
    assert_eq!(without["refresh"].as_array().unwrap().len(), 1, "{without}");
    fs::remove_file(alias).unwrap();
    let no_alias = report(&[], 0);
    assert_eq!(
        no_alias["refresh"].as_array().unwrap().len(),
        1,
        "{no_alias}"
    );
}

#[test]
fn the_next_day_plan_finds_the_git_checkout_behind_two_step_aliases() {
    let f = Fixture::new();
    let outside = f.root.join("synthetic-foreign-checkout");
    let commands = outside.join("commands");
    let aliases = f.root.join("home/.agents/commands");
    fs::create_dir_all(&commands).unwrap();
    fs::create_dir_all(&aliases).unwrap();
    for name in ["map-alpha.md", "map-beta.md"] {
        fs::write(
            commands.join(name),
            "---\ndescription: Synthetic external step\n---\n",
        )
        .unwrap();
        std::os::unix::fs::symlink(commands.join(name), aliases.join(name)).unwrap();
    }
    fs::write(
        f.root.join("records/settings.yaml"),
        "timezone: Etc/UTC\nwork_steps: [map-alpha, map-beta]\nwork_checkouts: [careerbrew]\n",
    )
    .unwrap();
    let day = f.root.join("records/day");
    fs::create_dir(&day).unwrap();
    fs::write(
        day.join("work-2026-11-20.json"),
        r#"{"day":"2026-11-20","rows":[],"handled":{},"questions":[],"start":{"preflight":[{"check":"synthetic","ok":true,"value":"saved fixture","safe":"no host check"}]}}"#,
    )
    .unwrap();
    // Use the same root for the built-in part and the primary checkout.
    let own_parts = built_in_parts();
    let primary = own_parts.ancestors().nth(3).unwrap();
    let tools = f.root.join("plan-bin");
    fs::create_dir(&tools).unwrap();
    std::os::unix::fs::symlink(f.root.join("bin/git"), tools.join("git")).unwrap();
    tool(
        &f.root,
        "unexpected",
        r#"echo "${0##*/}" >>"$FIXTURE/unexpected-tools"
exit 1"#,
    );
    for name in [
        "bash",
        "sh",
        "uv",
        "python",
        "python3",
        "careerbrew",
        "gh",
        "curl",
        "wget",
        "open",
        "xdg-open",
        "google-chrome",
        "chromium",
        "firefox",
        "ollama",
        "claude",
        "codex",
        "node",
        "npm",
        "osascript",
        "security",
        "ssh",
    ] {
        std::os::unix::fs::symlink(f.root.join("bin/unexpected"), tools.join(name)).unwrap();
    }
    let plan = || {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let proxy = format!("http://{}", listener.local_addr().unwrap());
        let out = std::thread::scope(|scope| {
            let child = scope.spawn(|| {
                f.run_at(
                    START,
                    &["day", "run", "--json"],
                    &[
                        ("GIT_CEILING_DIRECTORIES", f.root.to_str().unwrap()),
                        ("CAREERBREW_NATIVE_REPO", primary.to_str().unwrap()),
                        ("PATH", tools.to_str().unwrap()),
                        ("CAREERBREW_BIN_DIR", tools.to_str().unwrap()),
                        ("HTTP_PROXY", &proxy),
                        ("HTTPS_PROXY", &proxy),
                        ("http_proxy", &proxy),
                        ("https_proxy", &proxy),
                        ("GIT_ALLOW_PROTOCOL", ""),
                        ("CAREERBREW_LLM", "off"),
                    ],
                )
            });
            let mut count = 0;
            loop {
                // Observe completion before accepting so the last pass drains the queue.
                let finished = child.is_finished();
                match listener.accept() {
                    Ok(_) => count += 1,
                    Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                        if finished {
                            break;
                        }
                        std::thread::sleep(std::time::Duration::from_millis(5));
                    }
                    Err(err) => panic!("proxy accept failed: {err}"),
                }
            }
            assert_eq!(count, 0, "day plan contacted the proxy");
            child.join().unwrap()
        });
        let log = f.root.join("unexpected-tools");
        assert!(
            !log.try_exists().unwrap(),
            "unexpected tools: {}",
            fs::read_to_string(log).unwrap()
        );
        assert_eq!(out.status.code(), Some(0), "{out:?}");
        #[cfg(target_os = "linux")]
        {
            let trace = fs::read_to_string(f.root.join("plan.trace")).unwrap();
            let wrapper = tools.join("git");
            let allowed = [
                env!("CARGO_BIN_EXE_careerbrew-native"),
                wrapper.to_str().unwrap(),
                "/usr/bin/git",
            ];
            let mut executed = false;
            for line in trace.lines() {
                let call = line.split_whitespace().nth(1).unwrap_or_default();
                assert!(
                    !call.starts_with("execveat(")
                        && !call.starts_with("socket(AF_INET")
                        && !call.starts_with("connect(")
                        && !call.starts_with("sendto(")
                        && !call.starts_with("sendmsg("),
                    "unexpected system call in day plan"
                );
                if let Some(path) = call.strip_prefix("execve(\"") {
                    let path = path.split('"').next().unwrap();
                    assert!(allowed.contains(&path), "unexpected program in day plan");
                    executed |= path == "/usr/bin/git";
                }
            }
            assert!(executed);
        }
        let raw = String::from_utf8(out.stdout).unwrap();
        assert!(!raw.contains("synthetic-foreign-checkout"), "{raw}");
        assert!(!raw.contains("remote-canary"), "{raw}");
        assert!(out.stderr.is_empty(), "{:?}", out.stderr);
        serde_json::from_str::<Value>(&raw).unwrap()
    };
    let before = plan();
    let existing = before["start_of_day"]["checkouts"].as_array().unwrap();
    assert_eq!(existing.len(), 1, "{before}");
    git(&outside, &["init", "-q", "--template="]);
    git(&outside, &["add", "."]);
    git(&outside, &["commit", "-q", "-m", "Synthetic external step"]);
    let remote = "/synthetic-remote-canary-385.git";
    git(&outside, &["config", "remote.origin.url", remote]);
    fs::remove_file(f.root.join("git-calls")).unwrap();
    tool(
        &f.root,
        "git",
        r#"echo "$*" >>"$FIXTURE/git-calls"
result=$(/usr/bin/git "$@") && [ -n "$result" ] || { : >"$FIXTURE/git-failed"; exit 1; }
printf '%s\n' "$result""#,
    );
    let after = plan();
    // Refresh also runs commands such as fetch that can succeed silently.
    fs::remove_file(f.root.join("bin/git")).unwrap();
    assert!(!f.root.join("git-failed").exists());
    let calls = fs::read_to_string(f.root.join("git-calls")).unwrap();
    for line in calls.lines() {
        let (folder, args) = line.strip_prefix("-C ").unwrap().split_once(' ').unwrap();
        assert!(
            [
                primary,
                own_parts.as_path(),
                outside.as_path(),
                commands.as_path()
            ]
            .contains(&Path::new(folder)),
            "{line}"
        );
        assert!(
            matches!(
                args,
                "rev-parse --show-toplevel"
                    | "rev-parse --short=12 HEAD"
                    | "config --get remote.origin.url"
            ),
            "{line}"
        );
    }
    for folder in [&own_parts, &commands] {
        let lookup = format!("-C {} rev-parse --show-toplevel", folder.display());
        assert!(calls.lines().any(|call| call == lookup), "{calls}");
    }
    let checkouts = after["start_of_day"]["checkouts"].as_array().unwrap();
    assert_eq!(checkouts.len(), 2, "{before}\n{after}");
    let has_aliases = |row: &Value| {
        let Some(aliases) = row["for"].as_array() else {
            return false;
        };
        aliases.len() == 2
            && ["step:/map-alpha", "step:/map-beta"]
                .iter()
                .all(|name| aliases.iter().any(|alias| alias == *name))
    };
    let added = checkouts
        .iter()
        .find(|row| has_aliases(row))
        .unwrap_or_else(|| panic!("{after}"));
    let head = &added["commit"];
    assert_eq!(
        head.as_str().unwrap(),
        git(&outside, &["rev-parse", "--short=12", "HEAD"])
    );
    assert!(existing.iter().all(|row| row["commit"] != *head));
    let steps = after["steps"].as_array().unwrap();
    let own = git(&built_in_parts(), &["rev-parse", "--short=12", "HEAD"]);
    assert_eq!(steps.len(), 3);
    let builtin = steps
        .iter()
        .find(|row| row["step"] == "/careerbrew")
        .unwrap();
    assert_eq!(builtin["source"]["commit"], own);
    for name in ["/map-alpha", "/map-beta"] {
        let step = |plan: &Value| {
            plan["steps"]
                .as_array()
                .unwrap()
                .iter()
                .find(|row| row["step"] == name)
                .unwrap()["source"]["commit"]
                .clone()
        };
        assert_eq!(step(&before), "");
        assert_eq!(step(&after), *head);
    }

    git(
        &f.root,
        &["init", "-q", "--bare", "--template=", "foreign.git"],
    );
    // The canary address above made the remote's section; add it afresh.
    git(&outside, &["config", "--remove-section", "remote.origin"]);
    git(&outside, &["remote", "add", "origin", "../foreign.git"]);
    git(&outside, &["push", "-q", "-u", "origin", "HEAD"]);
    let builtin = built_in_parts();
    let update = f.start_at(
        START,
        &["--json", "--force"],
        &[
            ("GIT_CEILING_DIRECTORIES", f.root.to_str().unwrap()),
            ("CAREERBREW_COMMANDS_DIR", builtin.to_str().unwrap()),
        ],
    );
    assert_eq!(update.status.code(), Some(0), "{update:?}");
    let update: Value = serde_json::from_slice(&update.stdout).unwrap();
    assert_eq!(update["ok"], true, "{update}");
    let rows = update["refresh"].as_array().unwrap();
    let discovered: Vec<_> = rows.iter().filter(|row| row["after"] == *head).collect();
    assert_eq!(discovered.len(), 1, "{update}");
    assert!(has_aliases(discovered[0]));
}

#[test]
fn update_only_prints_skip_age_and_accepts_force() {
    let f = Fixture::new();
    assert_eq!(f.report(START, true)["ok"], true);
    f.calls();
    let out = f.start(START, &[]);
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(
        text.contains("refresh: skipped, passed 0 min ago"),
        "{text}"
    );
    assert_eq!(f.calls(), [PAGES_CHECK]);
}

/// The git fixtures of these proofs are repeatable: the same files, names and
/// dates give the same commit.
#[test]
fn synthetic_git_commits_repeat() {
    let dir = tempfile::tempdir().unwrap();
    let commit = |name: &str| {
        let repo = dir.path().join(name);
        fs::create_dir(&repo).unwrap();
        fs::write(repo.join("source.md"), "synthetic identity input\n").unwrap();
        let mut last = String::new();
        for args in [
            &["init", "-q", "--template="][..],
            &["add", "."],
            &["commit", "-q", "--no-gpg-sign", "-m", "synthetic source"],
            &["show", "-s", "--format=%H %an %ae %cn %ce %aI %cI", "HEAD"],
        ] {
            let out = Command::new("/usr/bin/git")
                .env_clear()
                .current_dir(&repo)
                .env("PATH", "/usr/bin:/bin")
                .env("HOME", &repo)
                .env("GIT_CONFIG_GLOBAL", "/dev/null")
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .env("GIT_AUTHOR_DATE", "2026-11-03T09:00:00-04:00")
                .env("GIT_COMMITTER_DATE", "2026-11-03T09:00:00-04:00")
                .env("GIT_AUTHOR_NAME", "Synthetic Fixture")
                .env("GIT_AUTHOR_EMAIL", "fixture@example.com")
                .env("GIT_COMMITTER_NAME", "Synthetic Fixture")
                .env("GIT_COMMITTER_EMAIL", "fixture@example.com")
                .args(args)
                .output()
                .unwrap();
            assert!(out.status.success(), "{args:?}: {out:?}");
            last = String::from_utf8(out.stdout).unwrap();
        }
        last
    };
    let first = commit("first");
    assert!(
        first.contains("Synthetic Fixture fixture@example.com"),
        "{first}"
    );
    assert_eq!(first, commit("second"));
}
