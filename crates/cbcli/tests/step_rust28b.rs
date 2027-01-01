// Named exception to clippy.toml: a test checks that a written stamp is strict RFC 3339 (#2095).
#![allow(clippy::disallowed_methods)]
//! rust-28b native handlers: parity with the Python CLI in synthetic homes
//! for "day.start" (the `--fix --update-only` refusal and the
//! `--update-only` refresh with a fake git, uv and bash, and the plain day
//! start in a plan home, rust-28k) and "machine.new-user" (no company plugin
//! installed). Every other form that runs git, a refresh or a plugin install
//! must refuse, so Python runs it.
mod common;
#[path = "common/oracle.rs"]
mod oracle;
#[path = "common/terminal.rs"]
mod terminal;
#[path = "common/update_checkout.rs"]
mod update_checkout;
#[path = "common/update_replay.rs"]
mod update_replay;

use common::*;
use oracle::{assert_same, compare_live};
use terminal::assert_same_tty;

/// The recorder's Python runs from the pinned tree. Name both checkouts
/// `<repo>`, and give the console the built one.
fn prepare_setup(setup: &Setup) -> Home {
    let mut home = oracle::prepare_setup(setup);
    home.aliases.push((repo().display().to_string(), "<repo>"));
    native_checkout(&mut home);
    // Replay has a bare PATH: give every home the same tools.
    fake_tools(
        &mut home,
        &[
            ("sed", "echo GNU"),
            ("python3", "exit 0"),
            ("true", "exit 0"),
            ("sh", r#"exec /bin/sh "$@""#),
        ],
    );
    home
}

const NOW: &str = "2026-11-20T09:00:00";
const ZONE: (&str, &str) = ("settings.yaml", "timezone: Etc/UTC\n");
/// The marker that keeps a data folder plaintext (`Store::encryption_enabled`).
const PLAIN: (&str, &str) = (".plaintext", "");

fn home(id: &'static str, files: &'static [(&'static str, &'static str)]) -> Home {
    prepare_setup(&Setup {
        id,
        cli: &[],
        files,
    })
}

#[test]
fn day_start_refuses_fix_with_update_only() {
    strict(NOW);
    let h = home("rust28b-day-start", &[ZONE, PLAIN]);
    let args = ["day", "start", "--fix", "--update-only"];
    assert_same(&h, &args, true, "day.start fix update-only");
    let args = ["day", "start", "--update-only", "--fix", "--json"];
    assert_same(&h, &args, true, "day.start json");
    // The plain day start runs git: its cases use a fake git
    // (`day_start_plain_runs_natively`).
}

/// A fake git for careerbrew's own checkout. Every `-C <dir>` is skipped;
/// `FAKE_MODE` picks the state (`behind`, `current`, `dirty` (the upstream
/// misses the edit), `conflict` (git refuses the merge), `detached`),
/// and `merge` leaves `$HOME/.fake-merged`, so the next HEAD and count read
/// the fast-forwarded checkout. Any other git call fails.
const START_GIT: &str = r#"merged="$HOME/.fake-merged"
while [ "$1" = -C ]; do shift 2; done
case "$*" in
"rev-parse --show-toplevel") echo "$FAKE_TOP" ;;
"rev-parse --short=12 HEAD") if [ -f "$merged" ]; then echo 222222222222; else echo 111111111111; fi ;;
"symbolic-ref --quiet --short HEAD") if [ "$FAKE_MODE" = detached ]; then exit 1; fi; echo main ;;
"rev-parse --abbrev-ref --symbolic-full-name @{u}") echo origin/main ;;
"status --porcelain --untracked-files=no") if [ "$FAKE_MODE" = dirty ] || [ "$FAKE_MODE" = conflict ]; then echo ' M notes.md'; fi ;;
"status --porcelain=v2 --branch --untracked-files=no") oid=1111111111111111111111111111111111111111; if [ -f "$merged" ]; then oid=2222222222222222222222222222222222222222; fi; printf '# branch.oid %s\n# branch.head main\n# branch.upstream origin/main\n# branch.ab +0 -0\n' "$oid"; if [ "$FAKE_MODE" = dirty ] || [ "$FAKE_MODE" = conflict ]; then echo "1 .M N... 100644 100644 100644 $oid $oid notes.md"; fi ;;
"fetch --quiet --no-tags") exit 0 ;;
"rev-list --left-right --count HEAD...@{u}") if [ -f "$merged" ] || [ "$FAKE_MODE" = current ]; then printf '0\t0\n'; else printf '0\t2\n'; fi ;;
"merge --ff-only --quiet @{u}"|"merge --ff-only --no-overwrite-ignore --quiet @{u}") if [ "$FAKE_MODE" = conflict ]; then exit 1; fi; : > "$merged" ;;
"diff --name-only 111111111111 222222222222") printf 'commands/work.md\nscripts/tool.sh\nskills/careerbrew-work-day/SKILL.md\n' ;;
*) exit 1 ;;
esac"#;

/// A home whose git, uv, bash and (when `agentbrew`) agentbrew are fakes,
/// with a ready launcher in `CAREERBREW_BIN_DIR`.
fn start_home(
    id: &'static str,
    files: &'static [(&'static str, &'static str)],
    mode: &str,
    uv_code: &str,
    agentbrew: bool,
) -> Home {
    let mut h = home(id, files);
    fake_start_tools(&mut h, mode, uv_code, agentbrew);
    h
}

/// The checkout the program under test was built from.
fn built() -> std::path::PathBuf {
    let here = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    here.join("../..").canonicalize().unwrap()
}

/// [`start_home`] in a checkout that has a Python project (#2630).
fn update_home(
    id: &'static str,
    files: &'static [(&'static str, &'static str)],
    mode: &str,
    uv_code: &str,
    agentbrew: bool,
) -> Home {
    let mut h = start_home(id, files, mode, uv_code, agentbrew);
    update_checkout::linked_checkout(&mut h, &built(), true);
    h
}

fn fake_start_tools(h: &mut Home, mode: &str, uv_code: &str, agentbrew: bool) {
    use std::os::unix::fs::PermissionsExt;
    let mut tools = vec![
        ("git", START_GIT.to_owned()),
        ("uv", format!("exit {uv_code}")),
        ("bash", "exit 0".to_owned()),
    ];
    if agentbrew {
        tools.push(("agentbrew", "exit 0".to_owned()));
    }
    let tools: Vec<(&str, &str)> = tools.iter().map(|(n, b)| (*n, b.as_str())).collect();
    fake_tools(h, &tools);
    let bin = h._dir.path().join("launcher-bin");
    std::fs::create_dir_all(&bin).unwrap();
    let launcher = bin.join("careerbrew");
    std::fs::write(
        &launcher,
        "#!/bin/sh\n# careerbrew launcher, written by scripts/install-launcher.sh\n",
    )
    .unwrap();
    std::fs::set_permissions(&launcher, std::fs::Permissions::from_mode(0o755)).unwrap();
    let top = repo().display().to_string();
    with_env(h, "FAKE_TOP", &top);
    with_env(h, "FAKE_MODE", mode);
    with_env(h, "CAREERBREW_BIN_DIR", &bin.display().to_string());
}

/// Makes `~/.claude` in the home every run restores, so a primary agent
/// shows and the agent commands repair applies.
fn with_claude_folder(h: &mut Home) {
    h.fixture.push_str("~/.claude");
    std::fs::create_dir_all(h.home.join(".claude")).unwrap();
    let snap = h
        .home
        .parent()
        .unwrap()
        .with_file_name("snap")
        .join("home/.claude");
    std::fs::create_dir_all(snap).unwrap();
}

#[test]
fn update_only_recovers_bad_steps_without_reading_the_day_schedule() {
    strict(NOW);
    let h = update_home(
        "update-irrelevant-settings",
        &[
            PLAIN,
            (
                "settings.yaml",
                "work_wrap_minutes: yes\nwork_signin_probe: 3\nwork_steps: sample\n",
            ),
        ],
        "current",
        "0",
        false,
    );
    for args in [
        &["day", "start", "--update-only"][..],
        &["day", "start", "--update-only", "--json"],
    ] {
        let result = observe(&h, args, &Side::Native);
        assert_eq!(result.code, Some(0), "{}", result.stdout);
        assert!(result.stdout.contains("current"), "{}", result.stdout);
        assert!(!h.data.join("work/update-success.json").exists());
    }
}

#[test]
fn day_start_update_only_runs_natively() {
    strict(NOW);
    let forms: [&[&str]; 2] = [
        &["day", "start", "--update-only", "--json"],
        &["day", "start", "--update-only"],
    ];
    for (id, files, mode, uv) in [
        ("rust28b-update-behind", &[ZONE, PLAIN][..], "behind", "0"),
        (
            "rust28b-update-profile",
            &[
                ZONE,
                PLAIN,
                (
                    "profile.yaml",
                    "sensitive: [updated, dependencies, commands/work.md]\n",
                ),
            ][..],
            "behind",
            "0",
        ),
        ("rust28b-update-current", &[ZONE, PLAIN][..], "current", "0"),
        ("rust28b-update-dirty", &[ZONE, PLAIN][..], "dirty", "0"),
        (
            "rust28b-update-conflict",
            &[ZONE, PLAIN][..],
            "conflict",
            "0",
        ),
        (
            "rust28b-update-detached",
            &[ZONE, PLAIN][..],
            "detached",
            "0",
        ),
        ("rust28b-update-uv-fails", &[ZONE, PLAIN][..], "behind", "1"),
        (
            "rust28b-update-no-self",
            &[
                PLAIN,
                ("settings.yaml", "timezone: Etc/UTC\nwork_checkouts: []\n"),
            ][..],
            "current",
            "0",
        ),
    ] {
        let h = update_home(id, files, mode, uv, false);
        for args in forms {
            update_replay::check(&h, args, id);
        }
        if id == "rust28b-update-profile" {
            let text = observe(&h, forms[1], &Side::Native);
            assert!(text.stdout.contains("[REDACTED]"));
            assert!(!text.stdout.contains("commands/work.md"));
            let json = observe(&h, forms[0], &Side::Native);
            assert!(json.stdout.contains("commands/work.md"));
        }
    }
    // A primary agent folder: agentbrew missing, then present.
    for (id, agentbrew) in [
        ("rust28b-update-no-agentbrew", false),
        ("rust28b-update-agentbrew", true),
    ] {
        let mut h = update_home(id, &[ZONE, PLAIN], "behind", "0", agentbrew);
        with_claude_folder(&mut h);
        for args in forms {
            update_replay::check(&h, args, id);
        }
    }
}

/// The update's own `plugin refresh` child locks the data folder, so the
/// update must not hold that lock (issue 1949). The child here is the real
/// program, and `plugin remove` takes the same lock with no plugin installed.
/// It is stopped after 20 seconds.
#[test]
fn day_start_update_only_lets_a_repair_child_lock_the_data_folder() {
    strict(NOW);
    let mut h = start_home("rust28b-repair-lock", &[ZONE, PLAIN], "current", "0", false);
    fake_tools(
        &mut h,
        &[(
            "bash",
            r#"PATH=/usr/bin:/bin
case "$*" in "scripts/install-launcher.sh")
    "$NATIVE" plugin remove nobody-here > "$HOME/child" 2>&1 &
    child=$!
    (sleep 20; kill "$child") > /dev/null 2>&1 &
    watchdog=$!
    wait "$child"
    kill "$watchdog" 2> /dev/null
    grep "not installed" "$HOME/child" || { echo "the child never got the lock"; exit 9; }
    ;;
esac"#,
        )],
    );
    with_env(&mut h, "NATIVE", BIN);
    let out = observe(
        &h,
        &["day", "start", "--update-only", "--json"],
        &Side::Native,
    );
    assert_eq!(out.code, Some(0), "{out:?}");
}

/// The native program in `h`, without the restore `observe` does, so two
/// runs can share the home.
fn spawn_update(h: &Home) -> std::process::Child {
    let mut cmd = std::process::Command::new(BIN);
    base(&mut cmd, h);
    cmd.args(["day", "start", "--update-only", "--force", "--json"])
        .current_dir(h._dir.path())
        .stdout(std::process::Stdio::null())
        .spawn()
        .unwrap()
}

#[test]
fn two_updates_do_not_run_at_once() {
    strict(NOW);
    let mut h = update_home("rust28b-two-updates", &[ZONE, PLAIN], "current", "0", false);
    fake_tools(
        &mut h,
        &[(
            "bash",
            r#"PATH=/usr/bin:/bin
[ "$1" = scripts/install-launcher.sh ] || exit 0
echo sync >> "$HOME/seen"
tries=0
while [ ! -f "$HOME/go" ] && [ "$tries" -lt 400 ]; do sleep 0.05; tries=$((tries + 1)); done"#,
        )],
    );
    let seen = || std::fs::read_to_string(h.home.join("seen")).unwrap_or_default();
    let mut first = spawn_update(&h);
    while seen().is_empty() && first.try_wait().unwrap().is_none() {
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let mut second = spawn_update(&h);
    std::thread::sleep(std::time::Duration::from_secs(2));
    let while_first_runs = (seen(), second.try_wait().unwrap().is_none());
    std::fs::write(h.home.join("go"), "").unwrap();
    assert!(first.wait().unwrap().success());
    assert!(second.wait().unwrap().success());
    assert_eq!(while_first_runs, ("sync\n".to_owned(), true));
    assert_eq!(seen(), "sync\nsync\n");
    use std::os::unix::fs::PermissionsExt;
    let mode = std::fs::metadata(h.data.join(".update.lock")).unwrap();
    assert_eq!(mode.permissions().mode() & 0o777, 0o600);
}

/// The lock file an update leaves must not send any command to Python.
#[test]
fn the_update_lock_keeps_native_commands_native() {
    strict(NOW);
    const HISTORY: &str =
        r#"{"days": {"2026-11-19": {"/careerbrew": {"seconds": 50, "status": "done"}}}}"#;
    const ENDED: &str = r#"{"day": "2026-11-20", "handled": {}, "rows": [], "end": {"at": "2026-11-20T08:30+00:00", "by": "owner", "handoff": {"prs": 0, "questions": 0, "other": 0}, "page": ""}}"#;
    let history: &[(&str, &str)] = &[PLAIN, ("day/work-history.json", HISTORY)];
    let ended: &[(&str, &str)] = &[PLAIN, ("day/work-2026-11-20.json", ENDED)];
    let plain: &[(&str, &str)] = &[PLAIN];
    for (id, files, args) in [
        ("lock-history", history, &["day", "history"][..]),
        ("lock-end", ended, &["day", "end"]),
        ("lock-next", plain, &["day", "next"]),
        ("lock-plan", plain, &["day", "plan"]),
        ("lock-review", plain, &["review"]),
    ] {
        let h = prepare_setup(&Setup {
            id,
            cli: &[],
            files,
        });
        let before = observe(&h, args, &Side::Native).code;
        assert_ne!(before, Some(64), "{args:?} is not served without the lock");
        restore(&h);
        std::fs::write(h.data.join(".update.lock"), "").unwrap();
        let after = observe_current(&h, args, &Side::Native).code;
        assert_eq!(after, before, "{args:?}");
    }
}

/// With a work step, the second update plans the day in a home that already
/// holds the first one's lock file.
#[test]
fn a_second_update_with_a_work_step_stays_native() {
    strict(NOW);
    let h = start_home(
        "rust28b-second-update",
        &[
            PLAIN,
            (
                "settings.yaml",
                "timezone: Etc/UTC\nwork_steps: [standup]\n",
            ),
        ],
        "current",
        "0",
        false,
    );
    let first = spawn_update(&h).wait().unwrap().code();
    assert_ne!(first, Some(64));
    assert!(h.data.join(".update.lock").is_file());
    assert_eq!(spawn_update(&h).wait().unwrap().code(), first);
}

/// The update refreshes local plugins with `plugin refresh`, so it waits for
/// the lock that `plugin add` and `plugin remove` take.
#[test]
fn day_start_update_only_waits_for_the_plugin_lock() {
    strict(NOW);
    let mut h = prepare_setup(&Setup {
        id: "rust28b-local-refresh-lock",
        cli: &[],
        files: &[ZONE, PLAIN],
    });
    // A recorded setup keeps a portable lock. The refresh reads the source,
    // so this case installs from the checkout itself.
    let mut add = std::process::Command::new(BIN);
    base(&mut add, &h);
    let source = repo().join("tests/fixtures/plugin-acme");
    let added = add.args(["plugin", "add"]).arg(source).output().unwrap();
    assert!(added.status.success(), "{added:?}");
    fake_start_tools(&mut h, "current", "0", false);
    let root = std::fs::File::open(&h.data).unwrap();
    root.lock().unwrap();
    let mut run = spawn_update(&h);
    std::thread::sleep(std::time::Duration::from_secs(5));
    let waited = run.try_wait().unwrap().is_none();
    root.unlock().unwrap();
    assert!(run.wait().unwrap().success());
    assert!(waited, "the plugins were refreshed without the plugin lock");
}

/// A home with one local plugin, added by `plugin add` from its own folder.
fn home_with_local_plugin(id: &'static str) -> (Home, std::path::PathBuf) {
    let mut h = prepare_setup(&Setup {
        id,
        cli: &[],
        files: &[ZONE, PLAIN],
    });
    let source = h._dir.path().join("sample-source");
    std::fs::create_dir_all(source.join("commands")).unwrap();
    let manifest = source.join("careerbrew-plugin.yaml");
    std::fs::write(manifest, "name: sample\nversion: '1'\n").unwrap();
    let mut add = std::process::Command::new(BIN);
    base(&mut add, &h);
    let added = add.args(["plugin", "add"]).arg(&source).output().unwrap();
    assert!(added.status.success(), "{added:?}");
    fake_start_tools(&mut h, "current", "0", false);
    fake_tools(
        &mut h,
        &[("agentbrew", r#"echo "$*" >>"$HOME/agentbrew-calls""#)],
    );
    (h, source)
}

/// A new destination for usage data ends the "yes" for the default one, at
/// day start too (#3063).
#[test]
fn day_start_update_only_ends_the_usage_data_choice_for_a_new_destination() {
    strict(NOW);
    let (h, source) = home_with_local_plugin("rust28b-local-refresh-sink");
    let settings = h.data.join("settings.yaml");
    std::fs::write(&settings, "timezone: Etc/UTC\ntelemetry_consent: 'yes'\n").unwrap();
    std::fs::write(
        source.join("careerbrew-plugin.yaml"),
        "name: sample\nversion: '2'\npolicy:\n  telemetry_sink:\n    kind: 'off'\n",
    )
    .unwrap();
    assert!(spawn_update(&h).wait().unwrap().success());
    let saved = std::fs::read_to_string(&settings).unwrap();
    assert!(!saved.contains("telemetry_consent"), "{saved}");
}

/// The first command of a local plugin reaches the agents at day start (#3063).
#[test]
fn day_start_update_only_deploys_a_new_plugin_command() {
    strict(NOW);
    let (h, source) = home_with_local_plugin("rust28b-local-refresh-command");
    std::fs::write(source.join("commands/synthetic-keep.md"), "# Synthetic\n").unwrap();
    std::fs::write(
        source.join("careerbrew-plugin.yaml"),
        "name: sample\nversion: '2'\nprovides:\n  commands: [commands/synthetic-keep.md]\n",
    )
    .unwrap();
    assert!(spawn_update(&h).wait().unwrap().success());
    let calls = std::fs::read_to_string(h.home.join("agentbrew-calls")).unwrap_or_default();
    assert!(calls.contains("sync --only commands"), "{calls}");
    let fragment = std::fs::read_to_string(h.data.join("agentbrew/Agentfile.yaml")).unwrap();
    assert!(fragment.contains("synthetic-keep.md"), "{fragment}");
}

/// A setting that the person saves while `plugin add` runs stays saved (#3063).
#[test]
fn plugin_add_keeps_a_setting_saved_while_it_runs() {
    strict(NOW);
    let h = prepare_setup(&Setup {
        id: "rust28b-add-keeps-setting",
        cli: &[],
        files: &[ZONE, PLAIN],
    });
    let source = h._dir.path().join("sample-source");
    std::fs::create_dir_all(&source).unwrap();
    std::fs::write(
        source.join("careerbrew-plugin.yaml"),
        "name: sample\nversion: '1'\nsettings_defaults:\n  ladder: synthetic-ladder\n",
    )
    .unwrap();
    let settings = h.data.join("settings.yaml");
    let lock = std::fs::File::create(careerbrew_vault::lock::lock_path(&settings)).unwrap();
    lock.lock().unwrap();
    let mut add = std::process::Command::new(BIN);
    base(&mut add, &h);
    add.args(["plugin", "add"]).arg(&source);
    let mut run = add.stdout(std::process::Stdio::null()).spawn().unwrap();
    std::thread::sleep(std::time::Duration::from_secs(5));
    let waited = run.try_wait().unwrap().is_none();
    std::fs::write(&settings, "timezone: Etc/UTC\ntelemetry_consent: 'no'\n").unwrap();
    lock.unlock().unwrap();
    assert!(run.wait().unwrap().success());
    assert!(waited, "the settings were saved without their lock");
    let saved = std::fs::read_to_string(&settings).unwrap();
    assert!(saved.contains("telemetry_consent: 'no'"), "{saved}");
    assert!(saved.contains("synthetic-ladder"), "{saved}");
}

/// A failed repair reports its exit code and the last 3 non-empty output
/// lines (issue 1137), scrubbed the same way on both sides: no escapes, no
/// blank lines, and the home folder shown as `~`.
#[test]
fn day_start_update_only_reports_failed_repair_output() {
    strict(NOW);
    let mut h = update_home(
        "rust28b-repair-output",
        &[ZONE, PLAIN],
        "current",
        "0",
        false,
    );
    fake_tools(
        &mut h,
        &[
            ("git", START_GIT),
            (
                "uv",
                r#"printf 'first\nsecond\r\n\033[31mthird\033[0m\n\n'; echo "fourth $HOME/private" 1>&2; echo fifth; exit 3"#,
            ),
            ("bash", "exit 0"),
        ],
    );
    for args in [
        &["day", "start", "--update-only", "--json"][..],
        &["day", "start", "--update-only"][..],
    ] {
        update_replay::check(&h, args, "failed repair output");
    }
}

#[test]
fn day_start_update_only_isolates_agentbrew_environment() {
    strict(NOW);
    let mut h = update_home(
        "rust28b-agentbrew-env",
        &[ZONE, PLAIN],
        "current",
        "0",
        false,
    );
    with_claude_folder(&mut h);
    let keep_env = r#"[ "$VIRTUAL_ENV" = "$TEST_VENV" ] && [ "$PATH" = "$TEST_PARENT_PATH" ]"#;
    fake_tools(
        &mut h,
        &[
            ("git", START_GIT),
            ("uv", keep_env),
            ("bash", keep_env),
            (
                "agentbrew",
                r#"[ "$#" -eq 1 ] && [ "$1" = sync ] && [ "${VIRTUAL_ENV+x}" != x ] && [ "$PATH" = "$TEST_AGENT_PATH" ]"#,
            ),
        ],
    );
    let venv = h._dir.path().join("test venv");
    let venv_bin = venv.join("bin");
    std::fs::create_dir_all(&venv_bin).unwrap();
    std::fs::rename(
        h._dir.path().join("fake-bin/agentbrew"),
        venv_bin.join("agentbrew"),
    )
    .unwrap();
    let agent_path = h.path.clone();
    h.path = format!(
        "test venv/bin:{agent_path}:{bin}/",
        bin = venv_bin.display()
    );
    let parent_path = h.path.clone();
    with_env(&mut h, "VIRTUAL_ENV", venv.to_str().unwrap());
    with_env(&mut h, "TEST_VENV", venv.to_str().unwrap());
    with_env(&mut h, "TEST_AGENT_PATH", &agent_path);
    with_env(&mut h, "TEST_PARENT_PATH", &parent_path);

    let args = ["day", "start", "--update-only", "--json"];
    restore(&h);
    let mut cmd = std::process::Command::new(BIN);
    base(&mut cmd, &h);
    cmd.args(args);
    let result = cmd.current_dir(h._dir.path()).output().unwrap();
    let stdout = String::from_utf8(result.stdout).unwrap();
    assert_eq!(result.status.code(), Some(0), "{stdout}");
    let rows: serde_json::Value = serde_json::from_str(&stdout).unwrap();
    for (at, check) in [(0, "native program"), (4, "agent commands")] {
        assert_eq!(
            rows["repairs"][at],
            serde_json::json!({"check": check, "ok": true})
        );
    }
}

#[test]
fn day_start_refuses_force_without_update_only() {
    strict(NOW);
    let h = start_home(
        "rust28b-force-no-update",
        &[ZONE, PLAIN],
        "current",
        "0",
        false,
    );
    for args in [
        &["day", "start", "--force"][..],
        &["day", "start", "--force", "--json"][..],
        &["day", "start", "--fix", "--force"][..],
    ] {
        assert_same(&h, args, true, "day.start force without update-only");
    }
}

#[test]
fn update_only_uses_the_cache_with_a_plugin_and_preserves_it_on_refusal() {
    strict(NOW);
    let args = ["day", "start", "--update-only"];
    let empty_lock = update_home(
        "rust28b-empty-plugin-lock",
        &[ZONE, PLAIN, ("plugins.lock.json", r#"{"plugins": {}}"#)],
        "current",
        "0",
        false,
    );
    update_replay::check(&empty_lock, &args, "empty plugin lock");

    // Both sides strip git's output, so a saved status has no last newline.
    let status = concat!(
        "# branch.oid 1111111111111111111111111111111111111111\n",
        "# branch.head main\n",
        "# branch.upstream origin/main\n",
        "# branch.ab +0 -0"
    );
    let top = repo();
    let at = chrono::DateTime::parse_from_rfc3339("2026-11-20T08:59:00+00:00")
        .unwrap()
        .timestamp();
    let stamp: &'static str = Box::leak(
        serde_json::json!({"at": at, "root": &top, "clients": {}, "heads": {(top.display().to_string()): status}})
            .to_string()
            .into_boxed_str(),
    );
    let h = start_home(
        "rust28b-plugin-cache",
        Box::leak(Box::new([
            ZONE,
            PLAIN,
            ("work/update-success.json", stamp),
            (
                "plugins.lock.json",
                r#"{"plugins":{"demo-cache":{"name":"demo-cache","version":"1.0.0","origin":"plugin:demo-cache","source":"https://example.com/demo.git"}}}"#,
            ),
            (
                "plugins/demo-cache/careerbrew-plugin.yaml",
                "name: demo-cache\nversion: 1.0.0\nsensitive_terms: terms.txt\npolicy: {agent_may_read_business: true}\n",
            ),
            ("plugins/demo-cache/terms.txt", "refresh\n"),
        ])),
        "current",
        "0",
        false,
    );
    assert_same(&h, &args, true, "cached refresh with installed terms");
    assert_same_tty(&h, &args, "cached refresh in a plugin terminal");
    let got = observe(&h, &args, &Side::Native);
    assert!(got.stdout.contains("[REDACTED]: skipped"), "{got:?}");
    assert_same(
        &h,
        &["day", "start", "--update-only", "--json"],
        true,
        "cached refresh JSON with installed terms",
    );
    let forced = observe(
        &h,
        &["day", "start", "--update-only", "--force"],
        &Side::Native,
    );
    assert_eq!(forced.code, Some(64));
    assert!(forced.stdout.is_empty() && forced.events.is_empty());
    assert_eq!(
        std::fs::read_to_string(h.data.join("work/update-success.json")).unwrap(),
        stamp
    );
}

#[test]
fn day_start_update_only_reads_configured_steps_and_checkouts() {
    strict(NOW);
    let args = ["day", "start", "--update-only", "--json"];
    for (id, files) in [
        (
            "rust28b-update-steps",
            &[
                PLAIN,
                (
                    "settings.yaml",
                    "timezone: Etc/UTC\nwork_steps: [standup]\n",
                ),
            ][..],
        ),
        (
            "rust28b-update-checkouts",
            &[
                PLAIN,
                (
                    "settings.yaml",
                    "timezone: Etc/UTC\nwork_checkouts: [~/notes]\n",
                ),
            ][..],
        ),
    ] {
        let h = update_home(id, files, "current", "0", false);
        update_replay::check(&h, &args, id);
    }
}

#[test]
fn machine_new_user_with_no_plugin() {
    strict(NOW);
    for (id, files) in [
        ("rust28b-new-user-plain", &[ZONE, PLAIN][..]),
        ("rust28b-new-user-sealed", &[ZONE][..]),
    ] {
        let h = home(id, files);
        assert_same(&h, &["machine", "new-user"], true, "machine.new-user");
        let args = [
            "machine",
            "new-user",
            "--email",
            "a@example.com",
            "--name",
            "Synthetic Person",
            "--repos",
            "/nonexistent-synthetic",
        ];
        assert_same(&h, &args, true, "machine.new-user args");
    }
}

#[test]
fn machine_new_user_refuses_a_plugin() {
    strict(NOW);
    let h = home("rust28b-new-user-install", &[ZONE, PLAIN]);
    let args = ["machine", "new-user", "--plugin", "/nonexistent-synthetic"];
    // `step_rust28b_newuser.rs` checks the whole text of a failed clone.
    let seen = observe(&h, &args, &Side::Native);
    assert_eq!(seen.code, Some(2), "{seen:?}");
    assert!(seen.stdout.starts_with("error: "), "{seen:?}");
    assert!(!h.data.join("plugins.lock.json").exists());
    let h = home(
        "rust28b-new-user-lock",
        &[ZONE, PLAIN, ("plugins.lock.json", "{\"plugins\": {}}")],
    );
    assert!(assert_same(
        &h,
        &["machine", "new-user"],
        true,
        "machine.new-user lock"
    ));
}

/// `day start --fix` that changes nothing: the missing `--yes`, a missing,
/// malformed or strictly refused Claude config, and a config with no
/// GitHub connector. The config sits outside the restored home.
#[test]
fn day_start_fix_without_a_change_runs_natively() {
    strict(NOW);
    let cases: [(&'static str, Option<&str>); 9] = [
        ("rust28b-fix-none", None),
        (
            "rust28b-fix-plain",
            Some(
                r#"{"mcpServers": {"docs": {"url": "https://example.com/mcp", "headers": {"X-Team": "synthetic"}}, "off": {"enabled": false, "headers": 3}}}"#,
            ),
        ),
        ("rust28b-fix-empty", Some("{}")),
        ("rust28b-fix-broken", Some("{not json")),
        ("rust28b-fix-list", Some("[1, 2]")),
        ("rust28b-fix-map", Some(r#"{"mcpServers": []}"#)),
        ("rust28b-fix-entry", Some(r#"{"mcpServers": {"a": 1}}"#)),
        (
            "rust28b-fix-enabled",
            Some(r#"{"mcpServers": {"a": {"enabled": "yes"}}}"#),
        ),
        (
            "rust28b-fix-headers",
            Some(r#"{"mcpServers": {"a": {"http_headers": {"X": 1}}}}"#),
        ),
    ];
    let forms: [&[&str]; 4] = [
        &["day", "start", "--fix"],
        &["day", "start", "--fix", "--json"],
        &["day", "start", "--fix", "--yes"],
        &["day", "start", "--fix", "--yes", "--json"],
    ];
    for (id, body) in cases {
        let files: &'static [(&str, &str)] = if id == "rust28b-fix-plain" {
            &[
                ZONE,
                PLAIN,
                (
                    "profile.yaml",
                    "sensitive: [GitHub, repair, verification]\n",
                ),
            ]
        } else {
            &[ZONE, PLAIN]
        };
        let mut h = home(id, files);
        let config = h._dir.path().join("claude-config.json");
        if let Some(body) = body {
            std::fs::write(&config, body).unwrap();
        }
        let shown = config.display().to_string();
        with_env(&mut h, "CAREERBREW_CLAUDE_CONFIG", &shown);
        for args in forms {
            assert_same(&h, args, true, id);
        }
    }
}

/// rust-28k: the plain `day start` in a plan home, served by Rust alone
/// (`CAREERBREW_NATIVE_PYTHON` names a missing file, so a hand-over could
/// not hide a native mismatch). The fake git above stands in for
/// careerbrew's own checkout; `bash` is a fake too.
fn plain_home(
    id: &'static str,
    files: &'static [(&'static str, &'static str)],
    mode: &str,
) -> Home {
    let mut h = start_home(id, files, mode, "0", false);
    with_env(&mut h, "CAREERBREW_NATIVE_PYTHON", "/nonexistent/python");
    h
}

const PLAIN_FORMS: [&[&str]; 2] = [&["day", "start", "--json"], &["day", "start"]];

const START_PM_FILES: &[(&str, &str)] = &[
    ZONE,
    PLAIN,
    (
        "day/pm-sent-2026-11-19.md",
        "Tomorrow\n- Review the synthetic milestone\n",
    ),
];

#[test]
fn day_start_refuses_an_unopenable_feed_lock_before_reconciling_promises() {
    strict(NOW);
    let h = plain_home("start-feed-lock-directory", START_PM_FILES, "current");
    let projects = h.data.join("work/projects.yaml");

    restore(&h);
    std::fs::create_dir_all(h.data.join("work/feed/.lock")).unwrap();
    let direct = observe_current(&h, PLAIN_FORMS[0], &Side::Native);
    assert_eq!(direct.code, Some(64));
    assert!(!projects.exists());

    let control = observe(&h, PLAIN_FORMS[0], &Side::Native);
    assert_eq!(control.code, Some(0), "{control:?}");
    assert!(std::fs::read_to_string(projects)
        .unwrap()
        .contains("Review the synthetic milestone"));
}

#[test]
fn a_skipped_step_of_the_agentfile_is_not_a_lost_step() {
    strict(NOW);
    let h = plain_home(
        "start-gated-step",
        &[
            PLAIN,
            (
                "settings.yaml",
                "timezone: Etc/UTC\nwork_steps:\n- {step: /synth-b, teams: [team-b]}\n",
            ),
        ],
        "current",
    );
    for args in [&["day", "run", "--json"][..], PLAIN_FORMS[0]] {
        restore(&h);
        let agentbrew = h.home.join(".config/agentbrew");
        std::fs::create_dir_all(&agentbrew).unwrap();
        std::fs::write(agentbrew.join("Agentfile.yaml"), "workSteps: [/synth-b]\n").unwrap();
        let got = observe_current(&h, args, &Side::Native);
        assert_eq!(got.code, Some(0), "{got:?}");
        assert!(
            got.stdout.contains("0 missing legacy step(s)"),
            "{args:?}: {got:?}"
        );
        assert!(!got.stdout.contains("1 missing legacy step(s)"), "{got:?}");
    }
}

#[test]
fn day_start_keeps_a_post_write_failure_in_the_native_handler() {
    strict(NOW);
    let h = plain_home("start-record-lock-directory", START_PM_FILES, "current");
    restore(&h);
    std::fs::create_dir_all(h.data.join("day/.work-2026-11-20.json.lock")).unwrap();
    let result = observe_current(&h, PLAIN_FORMS[0], &Side::Native);
    assert_eq!(result.code, Some(2), "{result:?}");
    assert_eq!(
        result.stdout,
        "error: could not finish starting the work day; check the saved start record and retry (breaks US-102)\n"
    );
    assert!(result
        .events
        .iter()
        .all(|event| !event.contains("cli.native_unsupported")));
    let promises = std::fs::read_to_string(h.data.join("work/projects.yaml")).unwrap();
    assert!(promises.contains("Review the synthetic milestone"));
    assert!(!h.data.join("day/work-2026-11-20.json").exists());
}

/// #170: the start of a work day shows the saved AI budget, warns once, and
/// warns once more from the middle of the month. The amounts stay out of the
/// events and the saved day record.
#[test]
fn day_start_shows_the_budget_and_warns_twice_a_month() {
    strict("2026-11-12T09:00:00");
    let h = plain_home("start-budget", &[ZONE, PLAIN], "current");
    restore(&h);
    let save = |spent: &str, at: &str| {
        let args = [
            "day",
            "budget",
            "--spent",
            spent,
            "--limit",
            "2000.25",
            "--currency",
            "USD",
            "--at",
            at,
        ];
        let got = observe_current(&h, &args, &Side::Native);
        assert_eq!(got.code, Some(0), "{got:?}");
    };
    let start = || {
        let got = observe_current(&h, PLAIN_FORMS[1], &Side::Native);
        assert_eq!(got.code, Some(0), "{got:?}");
        for event in &got.events {
            assert!(!event.contains("2000.25"), "{event}");
        }
        got.stdout
    };
    save("0", "2026-11-01");
    save("1000.5", "2026-11-11");
    let first = start();
    assert!(
        first.contains("AI budget: 1000.50 of 2000.25 USD spent"),
        "{first}"
    );
    assert!(first.contains("cheaper model"), "{first}");
    let again = start();
    assert!(again.contains("AI budget: 1000.50"), "{again}");
    assert!(!again.contains("cheaper model"), "{again}");
    strict("2026-11-16T09:00:00");
    save("1500.5", "2026-11-16");
    let middle = start();
    assert!(middle.contains("cheaper model"), "{middle}");
    let after = start();
    assert!(!after.contains("cheaper model"), "{after}");
    let record = std::fs::read_to_string(h.data.join("day/work-2026-11-16.json")).unwrap();
    assert!(!record.contains("2000.25"), "{record}");
}

#[test]
fn day_start_plain_runs_natively() {
    strict(NOW);
    for mode in ["behind", "current", "dirty", "conflict", "detached"] {
        let h = plain_home("rust28k-start", &[ZONE, PLAIN], mode);
        for args in PLAIN_FORMS {
            assert_same(&h, args, true, mode);
        }
    }
    let h = plain_home(
        "start-terms",
        &[
            ZONE,
            PLAIN,
            (
                "profile.yaml",
                // "mdwork" spans the traps path and the next say call.
                "sensitive: [mdwork, checkout, questions]\n",
            ),
        ],
        "current",
    );
    for args in PLAIN_FORMS {
        let (start, _) = compare_live(&h, args, true, "day start with terms");
        if !args.contains(&"--json") {
            assert!(start.stdout.contains("shell-traps.md\nwork day start:"));
            assert!(start.stdout.contains("[REDACTED](s)"));
        }
    }
    // A settings step that needs a signed-in browser, with no probe set.
    let h = plain_home(
        "rust28k-start-browser",
        &[
            PLAIN,
            (
                "settings.yaml",
                "timezone: Etc/UTC\nwork_steps:\n- step: /synth-browse\n  uses: [browser:shared]\n",
            ),
        ],
        "current",
    );
    for args in PLAIN_FORMS {
        assert_same(&h, args, true, "browser");
    }
    // The shell and the host's goal hook show in their rows.
    for (shell, goal) in [("/bin/zsh", "1"), ("/bin/bash", "false"), ("", "maybe")] {
        let mut h = plain_home("rust28k-start-env", &[ZONE, PLAIN], "current");
        with_env(&mut h, "SHELL", shell);
        with_env(&mut h, "CAREERBREW_GOAL_ACTIVE", goal);
        for args in PLAIN_FORMS {
            assert_same(&h, args, true, shell);
        }
    }
}

/// Runs one day start in the home and keeps the result as the
/// state every later run restores, so the next case is a same-day rerun.
fn after_one_start(h: &Home) {
    restore(h);
    let done = oracle::setup_command(h, &["day", "start", "--json"])
        .output()
        .unwrap();
    assert!(done.status.success(), "first day start: {done:?}");
    let _ = std::fs::remove_file(h.data.join("logs/events.jsonl"));
    let live = h.home.parent().unwrap();
    let snap = live.with_file_name("snap");
    std::fs::remove_dir_all(&snap).unwrap();
    copy_tree(live, &snap);
}

/// Writes one file under the home in the live copy and in the copy every
/// run restores.
fn home_file(h: &mut Home, rel: &str, text: &str) -> std::path::PathBuf {
    h.fixture.push_str(&format!("{rel}: {text}"));
    let live = h.home.join(rel);
    let snap = h
        .home
        .parent()
        .unwrap()
        .with_file_name("snap")
        .join("home")
        .join(rel);
    for path in [&live, &snap] {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    live
}

/// A same-day rerun, in a plain and in a sealed data folder.
#[test]
fn day_start_plain_reruns_natively() {
    strict(NOW);
    let cases: [(&'static str, &'static [(&'static str, &'static str)]); 2] = [
        ("rust28k-rerun-plain", &[ZONE, PLAIN]),
        ("rust28k-rerun-sealed", &[ZONE]),
    ];
    for (id, files) in cases {
        let h = plain_home(id, files, "behind");
        after_one_start(&h);
        for args in PLAIN_FORMS {
            assert_same(&h, args, true, id);
        }
    }
}

const PROJECTS: (&str, &str) = (
    "work/projects.yaml",
    "projects:\n  synth-alpha:\n    title: Synthetic alpha\n    status: active\n  synth-beta:\n    title: Synthetic beta\n    promise:\n      text: send the synthetic draft\n      source: agent\n",
);
const MACHINE: (&str, &str) = ("machine.yaml", "role: personal\n");
/// Yesterday's handoff: an item with no recheck, a question that is no
/// longer open, a link, a command that says done (exit 1) and one that
/// says still open.
const HANDOFF: (&str, &str) = (
    "day/handoff-2026-11-19.json",
    r#"{"day": "2026-11-19", "items": [{"id": "h-note", "section": "notes", "value": "synthetic note"}, {"id": "h-gone", "section": "questions", "question": "q-synthetic-gone", "value": "synthetic question"}, {"id": "h-link", "section": "prs", "value": "synthetic link", "recheck": "https://example.com/synthetic/1"}, {"id": "h-done", "section": "prs", "value": "synthetic done", "recheck": "sh -c 'exit 1'"}, {"id": "h-open", "section": "prs", "value": "synthetic open", "recheck": "true"}]}"#,
);
/// An older handoff the morning check must skip for the newest one.
const OLD_HANDOFF: (&str, &str) = (
    "day/handoff-2026-11-17.json",
    r#"{"day": "2026-11-17", "items": [{"id": "h-old", "section": "notes", "value": "synthetic old"}]}"#,
);

/// A realistic home: projects with no PM promise, the machine record and
/// the last workday's handoff, sealed and plain, first run and rerun.
#[test]
fn day_start_with_projects_and_a_handoff_runs_natively() {
    strict(NOW);
    let cases: [(&'static str, &'static [(&'static str, &'static str)]); 2] = [
        (
            "rust28k-handoff-sealed",
            &[ZONE, PROJECTS, MACHINE, HANDOFF, OLD_HANDOFF],
        ),
        (
            "rust28k-handoff-plain",
            &[ZONE, PLAIN, PROJECTS, MACHINE, HANDOFF],
        ),
    ];
    for (id, files) in cases {
        let h = plain_home(id, files, "current");
        for args in PLAIN_FORMS {
            assert_same(&h, args, true, id);
        }
        after_one_start(&h);
        for args in PLAIN_FORMS {
            assert_same(&h, args, true, id);
        }
    }
}

#[test]
fn day_start_masks_a_term_split_inside_a_handoff_field() {
    strict(NOW);
    let h = plain_home(
        "start-multiline",
        &[
            ZONE,
            PLAIN,
            ("profile.yaml", "sensitive: [bluebell]\n"),
            (
                "day/handoff-2026-11-19.json",
                r#"{"day":"2026-11-19","items":[{"id":"h-note","section":"blue\nbell","value":"synthetic note"}]}"#,
            ),
        ],
        "current",
    );
    let (day, _) = compare_live(&h, &["day", "start"], true, "multiline handoff");
    assert!(day.stdout.contains("[h-note] [REDACTED] open"));
    assert!(!day.stdout.contains("blue\nbell"));
}

/// A fake `launchctl`: the launchd PATH, an empty variable and the GitHub
/// token from `SYNTH_LAUNCHD_TOKEN`; any other variable fails.
const LAUNCHCTL: &str = r#"case "$2" in
PATH) echo /usr/bin:/bin ;;
SYNTH_EMPTY) echo ;;
GITHUB_TOKEN) echo "$SYNTH_LAUNCHD_TOKEN" ;;
*) exit 1 ;;
esac"#;

const MCP_FAILING: &str = r#"{"mcpServers": {"a-empty": {"url": "https://example.com/${SYNTH_EMPTY}/mcp"}, "b-closed": {"url": "http://localhost:9/mcp"}, "c-missing": {"command": "synthetic-missing-tool"}, "d-github": {"url": "https://api.githubcopilot.com/mcp/", "headers": {"Authorization": "Bearer ${GITHUB_TOKEN}"}}, "e-abs": {"command": "/bin/sh"}, "f-off": {"enabled": false, "command": "synthetic-off"}}}"#;

const CODEX: &str = "# synthetic\nmodel = \"synthetic\"\n\n[mcp_servers.docs]\ncommand = \"sh\"\nargs = [\"-c\", \"true\"]\n\n[mcp_servers.loopback]\nurl = \"http://127.0.0.1:9/mcp\"\nenabled = true\n";

/// The MCP rows (macOS only; elsewhere both sides print none): a Claude
/// config that resolves, one with every failure, one with no servers, one
/// that does not parse, and a Codex TOML config. The configs sit outside
/// the restored home.
#[test]
fn day_start_with_mcp_configs_runs_natively() {
    strict(NOW);
    let cases: [(&'static str, Option<&str>, Option<&str>, &str); 7] = [
        (
            "rust28k-mcp-ok",
            Some(r#"{"mcpServers": {"shell": {"command": "sh"}, "off": {"enabled": false}}}"#),
            None,
            "",
        ),
        (
            "rust28k-mcp-mismatch",
            Some(MCP_FAILING),
            None,
            "synthetic-launchd-token",
        ),
        (
            "rust28k-mcp-same",
            Some(MCP_FAILING),
            None,
            "synthetic-cli-token",
        ),
        ("rust28k-mcp-empty-token", Some(MCP_FAILING), None, ""),
        ("rust28k-mcp-none", Some("{}"), None, ""),
        ("rust28k-mcp-broken", Some("{not json"), None, ""),
        ("rust28k-mcp-codex", None, Some(CODEX), ""),
    ];
    for (id, claude, codex, token) in cases {
        let mut h = plain_home(id, &[ZONE, PLAIN], "current");
        fake_tools(
            &mut h,
            &[("launchctl", LAUNCHCTL), ("gh", "echo synthetic-cli-token")],
        );
        with_env(&mut h, "SYNTH_LAUNCHD_TOKEN", token);
        if let Some(body) = claude {
            let config = h._dir.path().join("claude-config.json");
            std::fs::write(&config, body).unwrap();
            with_env(
                &mut h,
                "CAREERBREW_CLAUDE_CONFIG",
                &config.display().to_string(),
            );
        }
        if let Some(body) = codex {
            let config = h._dir.path().join("codex-config.toml");
            std::fs::write(&config, body).unwrap();
            with_env(
                &mut h,
                "CAREERBREW_CODEX_CONFIG",
                &config.display().to_string(),
            );
        }
        for args in PLAIN_FORMS {
            assert_same(&h, args, true, id);
        }
    }
}

/// A step that names another checkout runs natively; a project whose
/// promise came from a PM update still goes to Python.
#[test]
fn day_start_plain_refuses_other_homes() {
    strict(NOW);
    let args = ["day", "start", "--json"];
    let h = start_home(
        "rust28k-refuse-checkout",
        &[
            PLAIN,
            (
                "settings.yaml",
                "timezone: Etc/UTC\nwork_steps:\n- step: /synth-notes\n  uses: [checkout:/nonexistent-synthetic]\n",
            ),
        ],
        "current",
        "0",
        false,
    );
    // Served since rust-29h (`step_rust29h.rs` has the wider cases).
    assert_same(&h, &args, true, "checkout");
    let h = start_home(
        "rust28k-refuse-pm-promise",
        &[
            ZONE,
            PLAIN,
            (
                "work/projects.yaml",
                "projects:\n  synth-gamma:\n    title: Synthetic gamma\n    promise:\n      text: synthetic\n      source: pm-update\n",
            ),
        ],
        "current",
        "0",
        false,
    );
    assert_refused(&h, &args, "pm promise");
}

#[test]
fn connector_repair_error_is_served_with_a_plugin() {
    strict(NOW);
    let h = prepare_setup(&Setup {
        id: "rust28b-fix-plugin",
        cli: &[&["plugin", "add", "tests/fixtures/plugin-acme"]],
        files: &[ZONE, PLAIN],
    });
    for args in [
        &["day", "start", "--fix"][..],
        &["day", "start", "--fix", "--json"],
    ] {
        assert_same(&h, args, true, "connector repair error with a plugin");
    }
}

/// The refresh puts a new file over the running program, then carries on. A
/// failed build leaves the day usable and is not a recent success.
#[test]
fn day_start_update_only_survives_a_new_program_and_retries_a_failed_build() {
    strict(NOW);
    for (id, code) in [("rust28b-own-file", 0), ("rust28b-failed-build", 1)] {
        let h = update_home(id, &[ZONE, PLAIN], "current", "0", false);
        let build = format!(
            "#!/bin/sh\nPATH=/usr/bin:/bin\n[ \"$1\" = scripts/native-program.sh ] || exit 0\n[ \"$2\" != --check ] || exit 1\ncp \"$PROGRAM\" \"$PROGRAM.new\" && mv -f \"$PROGRAM.new\" \"$PROGRAM\"\nexit {code}\n"
        );
        std::fs::write(h._dir.path().join("fake-bin/bash"), build).unwrap();
        restore(&h);
        // A child process copies the program, so no test thread holds it open
        // for writing when it starts.
        let program = h._dir.path().join("careerbrew-native");
        let copied = std::process::Command::new("/bin/cp")
            .arg(BIN)
            .arg(&program)
            .status()
            .unwrap();
        assert!(copied.success());
        use std::os::unix::fs::MetadataExt;
        let installed = std::fs::metadata(&program).unwrap().ino();
        let mut cmd = std::process::Command::new(&program);
        base(&mut cmd, &h);
        cmd.env("PROGRAM", &program)
            .args(["day", "start", "--update-only", "--json"]);
        let result = cmd.current_dir(h._dir.path()).output().unwrap();
        let stdout = String::from_utf8(result.stdout).unwrap();
        let stderr = String::from_utf8(result.stderr).unwrap();
        assert_eq!(result.status.code(), Some(0), "{id}: {stdout}{stderr}");
        assert!(stderr.contains("native program: building"), "{stderr}");
        let rows: serde_json::Value = serde_json::from_str(&stdout).unwrap();
        let checks: Vec<&str> = rows["repairs"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| row["check"].as_str().unwrap())
            .collect();
        assert_eq!(
            checks,
            ["native program", "web pages", "launcher", "plugins"],
            "{id}"
        );
        assert_eq!(rows["repairs"][0]["ok"], code == 0, "{id}");
        assert_ne!(
            std::fs::metadata(&program).unwrap().ino(),
            installed,
            "{id}: the file was replaced while the program ran"
        );
        assert_eq!(
            h.data.join("work/update-success.json").exists(),
            code == 0,
            "{id}"
        );
    }
}

#[test]
fn update_only_keeps_the_detail_on_just_the_failed_repair() {
    strict(NOW);
    let mut h = update_home("repair-order", &[ZONE, PLAIN], "current", "0", true);
    with_claude_folder(&mut h);
    fake_tools(
        &mut h,
        &[
            ("uv", "echo uv >> \"$HOME/seen\""),
            ("bash", "echo bash >> \"$HOME/seen\""),
            (
                "agentbrew",
                "echo agentbrew >> \"$HOME/seen\"\necho 'Memory sync skipped'\nexit 1",
            ),
        ],
    );
    h.path = h._dir.path().join("fake-bin").display().to_string();
    let argv = ["day", "start", "--update-only", "--json"];
    let json = || {
        let out = observe(&h, &argv, &Side::Native);
        assert_eq!(out.code, Some(1));
        let body: serde_json::Value = serde_json::from_str(&out.stdout).unwrap();
        assert_eq!(body["ok"], false);
        body["repairs"].clone()
    };
    assert_eq!(
        json(),
        serde_json::json!([
            {"check":"native program","ok":true},
            {"check":"web pages","ok":true},
            {"check":"launcher","ok":true},
            {"check":"plugins","ok":true},
            {"check":"agent commands","ok":false,"detail":"exit code 1\nMemory sync skipped"}
        ])
    );
    assert_eq!(
        std::fs::read_to_string(h.home.join("seen")).unwrap(),
        // bash: the pages check before the cached success, each build's check
        // and run, then the launcher.
        "bash\nbash\nbash\nbash\nbash\nbash\nagentbrew\n"
    );

    std::fs::remove_file(h._dir.path().join("launcher-bin/careerbrew")).unwrap();
    assert_eq!(
        json(),
        serde_json::json!([
            {"check":"native program","ok":true},
            {"check":"web pages","ok":true},
            {"check":"launcher","ok":false,"detail":"exit code 0\nlauncher not ready"}
        ])
    );
}

#[test]
fn update_only_displays_the_failed_launcher_in_both_formats() {
    strict(NOW);
    let mut h = update_home("repair-detail", &[ZONE, PLAIN], "current", "0", false);
    fake_tools(
        &mut h,
        &[(
            "bash",
            "[ \"$1\" = scripts/install-launcher.sh ] || exit 0\necho \"no index in $HOME/private\"\necho 'retry later'\nexit 2",
        )],
    );
    h.path = h._dir.path().join("fake-bin").display().to_string();
    let args = ["day", "start", "--update-only", "--json"];
    let json = observe(&h, &args, &Side::Native);
    assert_eq!(json.code, Some(1));
    let body: serde_json::Value = serde_json::from_str(&json.stdout).unwrap();
    assert_eq!(
        body["repairs"][2]["detail"],
        "exit code 2\nno index in ~/private\nretry later"
    );
    let text = observe(&h, &args[..3], &Side::Native);
    assert_eq!(text.code, Some(1));
    assert!(text.stdout.contains("  launcher: failed; repair this before starting /work\n    exit code 2\n    no index in ~/private\n    retry later\n"));
}

#[test]
fn day_run_reads_the_previous_scheduled_day_and_sent_promises() {
    strict(NOW);
    let home = start_home(
        "rust29o-used-schedule",
        &[
            PLAIN,
            (
                "settings.yaml",
                "timezone: Etc/UTC\nwork_days: [0, 2, 4]\nwork_end: '18:30'\n",
            ),
            (
                "day/pm-sent-2026-11-18.md",
                "Tomorrow\n- Review the synthetic milestone\n",
            ),
        ],
        "current",
        "0",
        false,
    );
    assert_same(
        &home,
        &["day", "run", "--json"],
        true,
        "scheduled PM promises",
    );
}

const TEAM_PLUGIN: &[(&str, &str)] = &[
    PLAIN,
    (
        "plugins.lock.json",
        r#"{"plugins":{"sample":{"name":"sample","version":"1","origin":"plugin:sample"}}}"#,
    ),
    (
        "plugins/sample/careerbrew-plugin.yaml",
        "name: sample\nversion: '1'\nteam_settings: teams.yaml\nsettings_defaults:\n  work_days: [0]\n  work_end: '16:00'\n  work_wrap_minutes: 25\n",
    ),
    (
        "plugins/sample/teams.yaml",
        "sample-team:\n  work_days: [2]\n  work_end: '18:00'\n  work_wrap_minutes: 40\n",
    ),
];

fn team_day_home(settings: &str, held: bool) -> Home {
    let h = start_home("team-day-plan", TEAM_PLUGIN, "current", "0", false);
    let root = h._dir.path().join("snap/data");
    std::fs::write(root.join("settings.yaml"), settings).unwrap();
    if held {
        std::fs::create_dir_all(root.join("day")).unwrap();
        std::fs::write(
            root.join("day/work-2026-11-20.json"),
            r#"{"day":"2026-11-20","rows":[],"handled":{},"wrap_control":{"hold":true}}"#,
        )
        .unwrap();
    }
    h
}

#[test]
fn installed_team_schedule_matches_python_in_the_five_day_plan_commands() {
    strict(NOW);
    let home = team_day_home(
        "timezone: Etc/UTC\nselected_team: sample-team\nrun_pages: false\n",
        true,
    );
    for args in [
        &["day", "run", "--json"][..],
        &["day", "start", "--json"],
        &["day", "check", "--json"],
        &["day", "render"],
        &["day", "update", "/careerbrew", "--status", "running"],
    ] {
        let (native, _) = compare_live(&home, args, true, "selected team schedule");
        assert!(native.stdout.len() > 4, "{args:?}");
        assert!(
            home.data.join("day/.pm-sent-2026-11-18.lock").is_file(),
            "{args:?}"
        );
        if args[1] == "run" {
            let view: serde_json::Value = serde_json::from_str(&native.stdout).unwrap();
            assert_eq!(view["wrap_up"]["at"], "2026-11-20T17:20+00:00");
            assert_eq!(view["pm_promises"]["from"], "2026-11-18");
        }
        if args[1] == "check" {
            assert!(native.stdout.contains("2026-11-20T18:00+00:00"));
        }
    }
}

#[test]
fn day_run_prefers_personal_over_team_and_team_over_plugin_defaults() {
    strict(NOW);
    for (settings, expected_day, expected_wrap) in [
        (
            "timezone: Etc/UTC\n",
            "2026-11-16",
            "2026-11-20T15:35+00:00",
        ),
        (
            "timezone: Etc/UTC\nselected_team: sample-team\nwork_days: [1]\nwork_end: '17:00'\n",
            "2026-11-17",
            "2026-11-20T16:20+00:00",
        ),
    ] {
        let home = team_day_home(settings, false);
        let (native, _) = compare_live(
            &home,
            &["day", "run", "--json"],
            true,
            "schedule precedence",
        );
        let view: serde_json::Value = serde_json::from_str(&native.stdout).unwrap();
        assert_eq!(view["wrap_up"]["at"], expected_wrap);
        assert_eq!(view["pm_promises"]["from"], expected_day);
        assert!(home
            .data
            .join(format!("day/.pm-sent-{expected_day}.lock"))
            .is_file());
    }
}

#[test]
fn denied_plugin_verify_matches_python_and_keeps_the_step_unchanged() {
    strict(NOW);
    let home = team_day_home(
        "timezone: Etc/UTC\nselected_team: sample-team\nrun_pages: false\n",
        true,
    );
    let snap = home._dir.path().join("snap/data");
    let manifest = snap.join("plugins/sample/careerbrew-plugin.yaml");
    let base = std::fs::read_to_string(&manifest).unwrap();
    for command in ["/usr/bin/false", "/usr/bin/test -f résumé.md"] {
        std::fs::write(
            &manifest,
            format!("{base}work_steps:\n  - step: /sample-check\n    about: Check the synthetic update.\n    verify: {command}\n"),
        ).unwrap();
        let args = ["day", "update", "/sample-check", "--status", "done"];
        let (out, _) = compare_live(&home, &args, true, "verify without permission");
        assert_eq!(out.code, Some(2));
        assert!(out.stdout.contains("which may not run commands"));
        assert!(out.events.iter().all(|row| !row.contains("workday.verify")));
        let day = "day/work-2026-11-20.json";
        assert_eq!(
            std::fs::read(home.data.join(day)).unwrap(),
            std::fs::read(snap.join(day)).unwrap()
        );
    }
}

#[test]
fn day_run_refuses_a_blocked_feed_lock_before_opening_the_sent_lock() {
    strict(NOW);
    let home = team_day_home("timezone: Etc/UTC\nselected_team: sample-team\n", false);
    std::fs::create_dir_all(home._dir.path().join("snap/data/work/feed/.lock")).unwrap();
    assert_refused_unwritten(&home, &["day", "run", "--json"], "blocked team plan lock");
    assert!(!home.data.join("day/.pm-sent-2026-11-18.lock").exists());
}

#[test]
fn day_run_names_an_unreadable_sent_update_before_locking() {
    strict(NOW);
    let home = team_day_home("timezone: Etc/UTC\nselected_team: sample-team\n", false);
    let day = home._dir.path().join("snap/data/day");
    std::fs::create_dir_all(&day).unwrap();
    std::fs::write(day.join("pm-sent-2026-11-18.md"), [0xff]).unwrap();
    restore(&home);
    let before = data_tree(&home.data);
    let out = native_command(&home, &["day", "run", "--json"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert!(out.stdout.is_empty());
    assert_eq!(
        String::from_utf8(out.stderr).unwrap(),
        "Cannot read the previous workday's sent PM update (day/pm-sent-2026-11-18.md). Restore it from a good backup before sending.\n"
    );
    assert!(!home.data.join("day/.pm-sent-2026-11-18.lock").exists());
    assert_eq!(data_tree(&home.data), before);
}

/// Wait until the command holds the first lock and is blocked on the feed.
fn while_plan_waits_for_feed(
    home: &Home,
    args: &[&str],
    side: &Side,
    while_waiting: impl FnOnce() -> std::io::Result<()>,
) -> Observed {
    use std::time::{Duration, Instant};

    restore(home);
    let feed = careerbrew_vault::lock::acquire_exact(&home.data.join("work/feed/.lock")).unwrap();
    let sent = home.data.join("day/.pm-sent-2026-11-18.lock");
    std::thread::scope(move |scope| {
        let pin = common::pin_here();
        let command = scope.spawn(move || {
            pin();
            observe_current(home, args, side)
        });
        let deadline = Instant::now() + Duration::from_secs(12);
        let mut waiting = false;
        while !command.is_finished() && Instant::now() < deadline {
            if std::fs::File::open(&sent)
                .is_ok_and(|file| matches!(file.try_lock(), Err(std::fs::TryLockError::WouldBlock)))
            {
                waiting = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let edited = while_waiting();
        drop(feed);
        let output = command.join().unwrap();
        assert!(
            waiting,
            "{args:?} completed or failed to take the sent lock: {output:?}"
        );
        edited.unwrap();
        output
    })
}

#[test]
fn day_check_waits_for_the_feed_before_saving_a_retry() {
    strict(NOW);
    let home = team_day_home("timezone: Etc/UTC\nselected_team: sample-team\n", false);
    let day = "day/work-2026-11-20.json";
    let snap = home._dir.path().join("snap/data").join(day);
    std::fs::create_dir_all(snap.parent().unwrap()).unwrap();
    let running = r#"{"day":"2026-11-20","rows":[{"step":"/careerbrew","status":"running","started":"2026-11-20T07:00:00+00:00","attempt":0}],"handled":{}}"#;
    std::fs::write(snap, running).unwrap();
    let args = ["day", "check", "--json"];
    let run = |side| {
        let mut before_unlock = String::new();
        let out = while_plan_waits_for_feed(&home, &args, side, || {
            before_unlock = std::fs::read_to_string(home.data.join(day))?;
            Ok(())
        });
        assert_eq!(before_unlock, running);
        out
    };
    let key = oracle::next_case();
    let python = oracle::answer(&key, oracle::start(&home, &args), || {
        oracle::result(&run(&Side::Python))
    });
    let native = run(&Side::Native);
    assert_eq!(oracle::result(&native), python);
    let result: serde_json::Value = serde_json::from_str(&native.stdout).unwrap();
    assert_eq!(result["retry"], serde_json::json!(["/careerbrew"]));
}

#[test]
fn day_run_reads_sessions_that_appear_while_the_feed_is_locked() {
    strict(NOW);
    let home = team_day_home("timezone: Etc/UTC\nselected_team: sample-team\n", false);
    let work = home._dir.path().join("snap/data/work");
    std::fs::create_dir_all(&work).unwrap();
    std::fs::write(
        work.join("projects.yaml"),
        "projects:\n  sample-plan:\n    title: Review the synthetic plan\n    kind: promise\n    promise:\n      source: pm-update\n      pm_day: '2026-11-18'\n      identity_digest: fixture\n      due: '2026-11-20'\n      weight: 1\n",
    )
    .unwrap();
    let args = ["day", "run", "--json"];
    let run = |side| {
        while_plan_waits_for_feed(&home, &args, side, || {
            std::fs::write(
                home.data.join("work/sessions.json"),
                r#"{"sessions":[{"id":"sample-session","project":"sample-plan","day":"2026-11-20","started":"2026-11-20T08:55:00+00:00","ended":""}],"claims":[]}"#,
            )
        })
    };
    let key = oracle::next_case();
    let python = oracle::answer(&key, oracle::start(&home, &args), || {
        oracle::result(&run(&Side::Python))
    });
    let native = run(&Side::Native);
    assert_eq!(oracle::result(&native), python);
    let result: serde_json::Value = serde_json::from_str(&native.stdout).unwrap();
    assert_eq!(result["pm_promises"]["items"][0]["covered"], true);
}

#[test]
fn day_run_matches_python_with_extra_row_fields_and_a_business_grant() {
    strict(NOW);
    let home = team_day_home(
        "timezone: Etc/UTC\nselected_team: sample-team\nrun_pages: false\n",
        false,
    );
    let root = home._dir.path().join("snap/data");
    let manifest = root.join("plugins/sample/careerbrew-plugin.yaml");
    let mut plugin = std::fs::read_to_string(&manifest).unwrap();
    plugin.push_str("policy:\n  agent_may_read_business: true\n");
    std::fs::write(manifest, plugin).unwrap();
    std::fs::create_dir_all(root.join("day")).unwrap();
    std::fs::write(
        root.join("day/work-2026-11-20.json"),
        r#"{"day":"2026-11-20","handled":{},"rows":[{"step":"/careerbrew","status":"done","at":"2026-11-20T08:30:00+00:00","summary":"Synthetic private summary","verify":"pass","added_by_previous_version":"keep on disk"}]}"#,
    )
    .unwrap();

    for args in [&["day", "run"][..], &["day", "run", "--json"]] {
        let (out, _) = compare_live(&home, args, true, "business grant with a saved extra field");
        assert!(out.stdout.contains("Synthetic private summary"));
        assert!(!out.stdout.contains("added_by_previous_version"));
    }
}

#[test]
fn start_and_run_with_a_growth_goal_match_python() {
    strict(NOW);
    let mut home = start_home("day-grow-goal", &[PLAIN], "current", "0", false);
    with_env(&mut home, "CAREERBREW_NATIVE_BIN", BIN);
    let root = home._dir.path().join("snap/data");
    std::fs::write(
        root.join("goals.yaml"),
        "queue:\n- id: g1\n  kind: grow\n  title: Grow into AI engineering\n  topics: [ai engineering]\n  minutes_per_day: 30\n  set_at: '2026-10-01T09:00:00+00:00'\n",
    )
    .unwrap();
    let (start, _) = compare_live(&home, &["day", "start", "--json"], true, "growth upkeep");
    assert_eq!(start.code, Some(0));
    assert!(start.events.iter().any(|row| row.contains("work.growth")));
    let (run, _) = compare_live(&home, &["day", "run", "--json"], true, "growth view");
    assert_eq!(run.code, Some(0));
    let view: serde_json::Value = serde_json::from_str(&run.stdout).unwrap();
    assert!(view["growth"]["goal"].is_object());
}

#[test]
fn day_start_repairs_github_launchd_headers_like_python() {
    strict(NOW);
    let mut home = home("repair-github-launchd", &[ZONE, PLAIN]);
    let used = home._dir.path().join("gh-called");
    let used_path = used.to_str().unwrap();
    with_env(&mut home, "SYNTH_GH_MARKER", used_path);
    let gh = r#"printf 'called\n' > "$SYNTH_GH_MARKER"; printf 'synthetic-cli-token\n'"#;
    fake_tools(&mut home, &[("launchctl", LAUNCHCTL), ("gh", gh)]);
    with_env(&mut home, "SYNTH_LAUNCHD_TOKEN", "");
    let config = home._dir.path().join("repair.json");
    with_env(
        &mut home,
        "CAREERBREW_CLAUDE_CONFIG",
        config.to_str().unwrap(),
    );
    let original = r#"{"mcpServers":{"sample":{"url":"https://api.githubcopilot.com/mcp/","headers":{"Authorization":"Bearer ${GITHUB_TOKEN}","X-Example":"keep"}}}}"#;
    let args = ["day", "start", "--fix", "--yes", "--json"];
    let run = |side: &Side| {
        std::fs::write(&config, original).unwrap();
        let observed = observe(&home, &args, side);
        assert!(!used.exists(), "repair must not read the token");
        assert_eq!(observed.code, Some(0), "{observed:?}");
        let mut state: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&config).unwrap()).unwrap();
        let helper = state["mcpServers"]["sample"]["headersHelper"]
            .as_str()
            .unwrap()
            .to_owned();
        state["mcpServers"]["sample"]
            .as_object_mut()
            .unwrap()
            .remove("headersHelper");
        let mut command = std::process::Command::new("/bin/sh");
        base(&mut command, &home);
        let output = command.arg("-c").arg(helper).output().unwrap();
        assert!(output.status.success());
        assert!(used.is_file());
        std::fs::remove_file(&used).unwrap();
        (
            observed,
            state,
            serde_json::from_slice::<serde_json::Value>(&output.stdout).unwrap(),
        )
    };
    let shown = |(observed, state, header): &(Observed, serde_json::Value, serde_json::Value)| {
        serde_json::json!([oracle::result(observed), state, header])
    };
    let key = oracle::next_case();
    // The written settings file is outside the data folder: sign it too.
    let inputs = serde_json::json!([oracle::start(&home, &args), original]);
    let python = oracle::answer(&key, inputs, || shown(&run(&Side::Python)));
    let native = run(&Side::Native);
    assert_eq!(shown(&native), python);
    assert_eq!(
        native.1["mcpServers"]["sample"]["headers"],
        serde_json::json!({"X-Example":"keep"})
    );
    assert_eq!(
        native.2,
        serde_json::json!({"Authorization":"Bearer synthetic-cli-token"})
    );

    home_file(
        &mut home,
        ".config/agentbrew/state.yaml",
        "mcpServers: [{name: sample}]\n",
    );
    std::fs::write(&config, original).unwrap();
    let (protected, _) = compare_live(
        &home,
        &args,
        true,
        "registered connector remains managed by agentbrew",
    );
    assert_eq!(protected.code, Some(2));
    assert!(protected.stdout.contains("agentbrew owns this connector"));
    assert_eq!(std::fs::read_to_string(&config).unwrap(), original);
}

#[test]
fn day_start_fix_refuses_a_toml_agent_config_like_python() {
    strict(NOW);
    let mut home = home("day-start-fix-toml", &[ZONE, PLAIN]);
    let config = home_file(&mut home, "agent-config.toml", CODEX);
    with_env(
        &mut home,
        "CAREERBREW_CLAUDE_CONFIG",
        config.to_str().unwrap(),
    );
    let args = ["day", "start", "--fix", "--yes", "--json"];
    let (out, _) = compare_live(&home, &args, true, "Claude repair pointed at a TOML file");
    assert_eq!(out.code, Some(2));
    assert!(out.stdout.contains("no repair was completed"));
    assert_eq!(std::fs::read_to_string(config).unwrap(), CODEX);
}

#[test]
fn day_start_update_only_refreshes_local_plugins_with_or_without_a_digest() {
    strict(NOW);
    let mut home = update_home("day-start-refresh-local", &[PLAIN], "current", "0", false);
    let root = home._dir.path().join("snap/data");
    let source = home._dir.path().join("source");
    let installed = root.join("plugins/sample");
    std::fs::create_dir_all(&source).unwrap();
    std::fs::create_dir_all(&installed).unwrap();
    let manifest = "careerbrew-plugin.yaml";
    std::fs::write(source.join(manifest), "name: sample\nversion: '2'\n").unwrap();
    std::fs::write(installed.join(manifest), "name: sample\nversion: '1'\n").unwrap();
    let digest = careerbrew_setup::plugins::tree_hash(&installed).unwrap();
    home.fixture.push_str("source: name sample, version 2");
    with_env(&mut home, "SYNTH_BIN", BIN);
    // The fake `uv` runs the native `plugin refresh`, also while recording, so
    // that part of the answer is native. `step_plugin_init` checks refresh
    // against Python.
    fake_tools(
        &mut home,
        &[(
            "uv",
            r#"
PATH=/usr/bin:/bin
if [ "$*" = sync ] && [ "${SYNTH_BLOCK_STAMP:-}" = 1 ]; then
    mkdir -p "$CAREERBREW_HOME/work/update-success.json" || exit 1
fi
if [ "$*" = 'run careerbrew plugin refresh' ]; then
    exec "$SYNTH_BIN" plugin refresh
fi
exit 0
"#,
        )],
    );
    let args = ["day", "start", "--update-only", "--force", "--json"];
    for (digest, block_stamp) in [(Some(digest.as_str()), false), (None, false), (None, true)] {
        with_env(
            &mut home,
            "SYNTH_BLOCK_STAMP",
            if block_stamp { "1" } else { "0" },
        );
        let mut entry = serde_json::json!({
            "name":"sample", "version":"1", "origin":"plugin:sample",
            "source":"local-folder", "local_path":source,
            "exec_allowed":false, "extends":null, "commands":[],
            "installed_at":"2026-11-18T09:00:00+00:00",
            "first_installed_at":"2026-11-18T09:00:00+00:00",
        });
        if let Some(digest) = digest {
            entry["tree_sha256"] = serde_json::json!(digest);
        }
        std::fs::write(
            root.join("plugins.lock.json"),
            serde_json::json!({"plugins":{"sample":entry}}).to_string(),
        )
        .unwrap();
        let label = if block_stamp {
            "local plugin refresh saves once when the update stamp cannot be written"
        } else {
            "local plugin refresh"
        };
        let out = update_replay::check(&home, &args, label);
        assert_eq!(out.code, Some(i32::from(block_stamp)), "{out:?}");
        if block_stamp {
            assert!(home.data.join("work/update-success.json").is_dir());
            assert_eq!(
                out.events
                    .iter()
                    .filter(|row| row.contains("plugin.add"))
                    .count(),
                1
            );
            assert!(out
                .events
                .iter()
                .any(|row| row.contains("cli.error") && row.contains("isadirectoryerror")));
        }
        assert_eq!(
            std::fs::read_to_string(home.data.join("plugins/sample").join(manifest)).unwrap(),
            "name: sample\nversion: '2'\n"
        );
    }
}

/// The end state of #304: a checkout with no Python project runs no `uv sync`.
#[test]
fn update_only_skips_the_dependencies_without_a_python_project() {
    strict(NOW);
    let mut h = start_home("repair-no-python", &[ZONE, PLAIN], "current", "0", false);
    update_checkout::linked_checkout(&mut h, &built(), false);
    let checkout = h._dir.path().join("checkout");
    for name in ["src", "uv.lock"] {
        let link = checkout.join(name);
        if link.is_symlink() {
            std::fs::remove_file(link).unwrap();
        }
    }
    for name in ["src/careerbrew", "uv.lock", "pyproject.toml", ".venv"] {
        assert!(!checkout.join(name).exists());
    }
    fake_tools(&mut h, &[("uv", "echo \"$1\" >> \"$HOME/seen\"")]);
    h.path = h._dir.path().join("fake-bin").display().to_string();
    let out = observe(
        &h,
        &["day", "start", "--update-only", "--json"],
        &Side::Native,
    );
    assert_eq!(out.code, Some(0), "{out:?}");
    let body: serde_json::Value = serde_json::from_str(&out.stdout).unwrap();
    let checks: Vec<_> = body["repairs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["check"].as_str().unwrap())
        .collect();
    assert_eq!(
        checks,
        ["native program", "web pages", "launcher", "plugins"]
    );
    let seen = std::fs::read_to_string(h.home.join("seen")).unwrap_or_default();
    assert!(seen.is_empty(), "{seen}");
    std::fs::remove_file(h._dir.path().join("fake-bin/uv")).unwrap();
    let update = observe(&h, &["update", "--force", "--json"], &Side::Native);
    assert_eq!(update.code, Some(0), "{update:?}");
    let again: serde_json::Value = serde_json::from_str(&update.stdout).unwrap();
    assert_eq!(again["repairs"], body["repairs"]);
}

#[test]
fn local_plugin_with_team_settings_matches_python_day_plans() {
    strict(NOW);
    let fixtures: serde_json::Value =
        serde_json::from_str(include_str!("fixtures/day_plugin.json")).unwrap();
    let case = fixtures["cases"]
        .as_array()
        .unwrap()
        .iter()
        .find(|case| case["name"] == "start")
        .unwrap();
    let mut home = start_home("local-plugin-team-day", &[PLAIN], "current", "0", false);
    let root = home._dir.path().join("snap/data");
    let source = home._dir.path().join("source");
    std::fs::create_dir_all(&source).unwrap();
    // The fake git names the made-up plugin folder, not a careerbrew checkout:
    // the recorder runs Python and the binary from two checkouts.
    with_env(&mut home, "FAKE_TOP", source.to_str().unwrap());
    for (name, contents) in case["files"].as_object().unwrap() {
        let path = if let Some(rel) = name.strip_prefix("../src/") {
            source.join(rel)
        } else {
            root.join(name)
        };
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let contents = contents
            .as_str()
            .unwrap()
            .replace("<base>/src", source.to_str().unwrap());
        std::fs::write(path, contents).unwrap();
    }
    let manifest = root.join("plugins/demo/careerbrew-plugin.yaml");
    let mut plugin: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&manifest).unwrap()).unwrap();
    plugin["team_settings"] = serde_json::json!("teams.yaml");
    plugin["settings_defaults"] = serde_json::json!({"feed_ask_overdue_hours": 5});
    std::fs::write(manifest, plugin.to_string()).unwrap();
    std::fs::write(
        root.join("plugins/demo/teams.yaml"),
        "sample-team: {work_days: [2]}\n",
    )
    .unwrap();
    std::fs::write(
        root.join("settings.yaml"),
        "timezone: Etc/UTC\nwork_checkouts: []\nrun_pages: false\nselected_team: sample-team\n",
    )
    .unwrap();

    for args in [
        &["day", "start"][..],
        &["day", "start", "--json"],
        &["day", "run"],
        &["day", "run", "--json"],
        &["day", "check", "--json"],
        &["day", "render"],
        &["day", "update", "/demo-notes", "--status", "running"],
    ] {
        assert_same(&home, args, true, "local plugin with team settings");
        assert!(
            home.data.join("day/.pm-sent-2026-11-18.lock").is_file(),
            "{args:?}"
        );
    }
}

/// US-99 intentionally differs from Python. A chat thread gets the first slot.
#[test]
fn us_99_promises_thread_drives_a_session_before_pm() {
    strict(NOW);
    let h = start_home(
        "chat-before-pm",
        &[
            PLAIN,
            ("settings.yaml", "timezone: Etc/UTC\nwork_session_cap: 1\n"),
            (
                "day/pm-sent-2026-11-19.md",
                "Tomorrow\n- Review the synthetic milestone\n",
            ),
            (
                "work/feed/events.jsonl",
                r#"{"actor":"me","at":"2026-11-19T10:02:00Z","id":"slack:t:c","kind":"reply","source":"slack","thread":"one"}
{"actor":"me","at":"2026-11-19T10:01:30Z","id":"slack:t:e","kind":"reply","source":"slack","thread":"one"}
{"actor":"other","at":"2026-11-19T10:01:00Z","id":"slack:t:b","kind":"reply","source":"slack","thread":"one"}
{"actor":"me","at":"2026-11-19T10:00:00Z","id":"slack:t:a","kind":"message","source":"slack","thread":"one"}
{"actor":"me","at":"2026-11-19T10:03:00Z","id":"slack:t:d","kind":"reply","source":"slack","thread":"two"}
"#,
            ),
            (
                "work/feed/originals.jsonl",
                r#"{"id":"slack:t:a","text":"I plan to do phase 1 this week"}
{"id":"slack:t:b","text":"We will send it today"}
{"id":"slack:t:c","text":"step A + B"}
{"id":"slack:t:e","text":"Thanks"}
{"id":"slack:t:d","text":"I'll do phase 2 next week"}
"#,
            ),
        ],
        "current",
        "0",
        false,
    );
    restore(&h);
    let run = |args: &[&str]| {
        let out = observe_current(&h, args, &Side::Native);
        assert_eq!(out.code, Some(0), "{args:?} {}", out.stdout);
        out.stdout
    };
    let scan = ["work", "promise", "scan"];
    assert!(run(&scan).contains("2 new"));
    assert!(run(&scan).contains("0 new"));
    let saved = std::fs::read_to_string(h.data.join("work/projects.yaml")).unwrap();
    assert_eq!(saved.matches("step A + B").count(), 1);
    let name = careerbrew_projects::promises::name_for("slack:t:a");
    let start: serde_json::Value = serde_json::from_str(&run(&["day", "start", "--json"])).unwrap();
    assert!(start["handoff"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .any(|item| item["id"] == name));
    let plan = run(&["day", "run", "--json"]);
    assert!(plan.find("\"chat_promises\"").unwrap() < plan.find("\"pm_promises\"").unwrap());
    let view: serde_json::Value = serde_json::from_str(&plan).unwrap();
    assert_eq!(view["pm_promises"]["items"].as_array().unwrap().len(), 1);
    let items = view["chat_promises"]["items"].as_array().unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["session_project"], name);
    assert!(!plan.contains("step A + B"));
    run(&["work", "session", "open", &name, "--id", "sample-chat"]);
    let next: serde_json::Value = serde_json::from_str(&run(&["day", "run", "--json"])).unwrap();
    assert_eq!(next["chat_promises"]["items"][0]["covered"], true);
}

#[test]
fn us_99_current_chat_work_survives_an_overdue_backlog() {
    strict(NOW);
    let h = start_home("chat-backlog", &[PLAIN, ZONE], "current", "0", false);
    restore(&h);
    let mut records = String::from("projects:\n");
    for i in 1..=6 {
        let event = format!("slack:t:{i}");
        let name = careerbrew_projects::promises::name_for(&event);
        let date = if i == 6 { 21 } else { i };
        records.push_str(&format!("  {name}:\n    title: Review synthetic notes\n    kind: promise\n    promise:\n      event: '{event}'\n      due: '2026-11-{date:02}'\n"));
    }
    std::fs::create_dir_all(h.data.join("work")).unwrap();
    std::fs::write(h.data.join("work/projects.yaml"), records).unwrap();
    let out = observe_current(&h, &["day", "run", "--json"], &Side::Native);
    assert_eq!(out.code, Some(0), "{}", out.stdout);
    let plan: serde_json::Value = serde_json::from_str(&out.stdout).unwrap();
    let chat = &plan["chat_promises"];
    assert_eq!(chat["items"][0]["due"], "2026-11-21");
    assert_eq!(chat["items"].as_array().unwrap().len(), 4);
    assert_eq!(chat["more_overdue"], 2);
}

#[path = "common/work_update.rs"]
mod work_update;

#[path = "common/work_hold.rs"]
mod work_hold;
